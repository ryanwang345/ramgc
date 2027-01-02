use crate::state::{ProcessEntry, StorageCategoryKind};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcFilterPreset {
    All,
    Dev,
    Ai,
    Vm,
    Orphan,
    Frozen,
    Ports,
}

impl ProcFilterPreset {
    pub const ALL: [ProcFilterPreset; 7] = [
        ProcFilterPreset::All,
        ProcFilterPreset::Dev,
        ProcFilterPreset::Ai,
        ProcFilterPreset::Vm,
        ProcFilterPreset::Orphan,
        ProcFilterPreset::Frozen,
        ProcFilterPreset::Ports,
    ];

    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Dev,
            Self::Dev => Self::Ai,
            Self::Ai => Self::Vm,
            Self::Vm => Self::Orphan,
            Self::Orphan => Self::Frozen,
            Self::Frozen => Self::Ports,
            Self::Ports => Self::All,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::All => Self::Ports,
            Self::Dev => Self::All,
            Self::Ai => Self::Dev,
            Self::Vm => Self::Ai,
            Self::Orphan => Self::Vm,
            Self::Frozen => Self::Orphan,
            Self::Ports => Self::Frozen,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Dev => "Dev",
            Self::Ai => "AI",
            Self::Vm => "VM",
            Self::Orphan => "Orphan",
            Self::Frozen => "Frozen",
            Self::Ports => "Ports",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Dev => "Dev",
            Self::Ai => "AI",
            Self::Vm => "VM",
            Self::Orphan => "Orp",
            Self::Frozen => "Frz",
            Self::Ports => "Prt",
        }
    }

    pub fn matches(self, p: &ProcessEntry) -> bool {
        match self {
            Self::All => true,
            Self::Dev => p.is_dev,
            Self::Ai => p.is_ai,
            Self::Vm => p.is_vm,
            Self::Orphan => p.is_orphan,
            Self::Frozen => p.is_frozen,
            Self::Ports => !p.ports.is_empty(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortMode {
    Memory,
    Cpu,
    DiskIo,
    Growth,
    PidOrTasks,
    User,
    Command,
    Ports,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskModalTab {
    Storage,
    DevCache,
    LargeFiles,
    SystemFiles,
    Browser,
    SystemJunk,
}

impl DiskModalTab {
    pub const ALL: [DiskModalTab; 6] = [
        DiskModalTab::Storage,
        DiskModalTab::DevCache,
        DiskModalTab::LargeFiles,
        DiskModalTab::SystemFiles,
        DiskModalTab::Browser,
        DiskModalTab::SystemJunk,
    ];

    pub fn next(self) -> Self {
        match self {
            Self::Storage => Self::DevCache,
            Self::DevCache => Self::LargeFiles,
            Self::LargeFiles => Self::SystemFiles,
            Self::SystemFiles => Self::Browser,
            Self::Browser => Self::SystemJunk,
            Self::SystemJunk => Self::Storage,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Storage => Self::SystemJunk,
            Self::DevCache => Self::Storage,
            Self::LargeFiles => Self::DevCache,
            Self::SystemFiles => Self::LargeFiles,
            Self::Browser => Self::SystemFiles,
            Self::SystemJunk => Self::Browser,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileSortMode {
    Size,
    Name,
    Modified,
    Kind,
}

impl FileSortMode {
    pub fn next(self) -> Self {
        match self {
            Self::Size => Self::Name,
            Self::Name => Self::Modified,
            Self::Modified => Self::Kind,
            Self::Kind => Self::Size,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskDeleteKind {
    Trash,
    Permanent,
    EmptyTrash,
    CleanSystemJunk,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetModalTab {
    WifiDevices,
    Topology,
    Ports,
    Bluetooth,
    IoDevices,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiAction {
    // Global / Main Dashboard
    OpenCpu,
    OpenGpu,
    OpenRam,
    OpenDisk,
    OpenNet,
    OpenWifi,
    OpenTopology,
    OpenBluetooth,
    OpenIo,
    OpenFan,
    OpenSystem,
    OpenHelp,
    CycleTheme,
    ToggleLang,
    ToggleCompact,
    TogglePause,
    Quit,
    CloseModal,

    // Confirmation dialog
    ConfirmOk,
    ConfirmCancel,

    // RAM Free Up Modal (100% user-driven)
    RamToggleCheck,
    RamTerm,
    RamKill,
    RamFreeze,
    RamResume,
    RamResumeAll,
    RamPurgeCache,
    RamToggleSort,
    RamSortBy(SortMode),
    RamToggleGroup,
    RamSetPreset(ProcFilterPreset),
    RamStartFilter,
    RamInspect,
    RamCloseInspect,
    RamSelectAllVisible,
    RamSelectRow(usize, bool), // (visible_index, clicked_checkbox)

    // Disk Detail & Apple-Style Full Storage / File Manager Modal
    DiskSetTab(DiskModalTab),
    DiskOpenCategory(StorageCategoryKind),
    DiskCloseCategory,
    DiskEmptyTrash,
    DiskRequestCleanJunk,
    DiskOpenCategoryRoot,
    DiskBreadcrumbJump(usize),
    DiskRescan,
    DiskSelectRow(usize, bool), // (visible_index, clicked_checkbox)
    DiskOpenVolume(usize),
    DiskToggleCheck,
    DiskSelectAll,
    DiskCycleSort,
    DiskCycleMinSize,
    DiskToggleHidden,
    DiskStartFilter,
    DiskStartRename,
    DiskCalcSizes,
    DiskParentDir,
    DiskJumpRoot(usize),
    DiskOpenOrInspect,
    DiskBrowseSelected,
    DiskCloseInspect,
    DiskRevealFinder,
    DiskRequestTrash,
    DiskRequestDelete,
    DiskConfirmOk,
    DiskConfirmCancel,

    // Net, Wi-Fi Devices, Topology, Ports, Bluetooth & I/O Modal
    NetTermPort,
    NetRefresh,
    NetToggleView,
    NetToggleChartZoom,
    NetSelectPort(usize),
    NetSelectDevice(usize),
    NetSelectTopoNode(usize),
    NetSelectBtDevice(usize),
    NetSelectIoDevice(usize),
    IoOpenMonitor,
    IoCloseMonitor,
    IoResetPeak,
    IoToggleLayout,

    // Smart Fan & Cooling Control Modal
    FanSetAuto,
    FanSetGame,
    FanSetBoost,
    FanSetManual,
    FanStepUp,
    FanStepDown,
    FanToggleDetails,
    FanBoostPick(u8),
    FanBoostConfirm,
    FanBoostCancel,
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

/// Compute terminal display column width accurately (handles wide Unicode/emoji).
pub fn display_width(s: &str) -> u16 {
    Span::raw(s).width() as u16
}

/// Truncate a string to fit within `max_w` display columns, adding `…` if truncated.
pub fn truncate_to_width(s: &str, max_w: u16) -> String {
    if max_w == 0 {
        return String::new();
    }
    if display_width(s) <= max_w {
        return s.to_string();
    }
    if max_w == 1 {
        return "…".to_string();
    }
    let target = max_w - 1;
    let mut out = String::new();
    let mut w = 0u16;
    for ch in s.chars() {
        let mut buf = [0u8; 4];
        let cw = display_width(ch.encode_utf8(&mut buf));
        if w + cw > target {
            break;
        }
        out.push(ch);
        w += cw;
    }
    out.push('…');
    out
}

/// Shared row-packing layout for `button_bar_rows` and `render_button_bar`.
/// Guarantees 100% parity between reserved height and rendered rows, with right-edge
/// breathing room so CJK double-width characters never clip on narrow mobile terminals.
fn pack_button_rows(width: u16, buttons: &[ActionButton<'_>]) -> Vec<Vec<(usize, u16, u16)>> {
    if width == 0 || buttons.is_empty() {
        return Vec::new();
    }
    let lead = if width >= 30 { 1u16 } else { 0u16 };
    // Keep 1 col right safety margin when width allows so wide CJK glyphs never clip at edge
    let right_limit = if width >= 24 { width - 1 } else { width };
    let usable_w = right_limit.saturating_sub(lead).max(1);

    let mut rows: Vec<Vec<(usize, u16, u16)>> = Vec::new();
    let mut cur_row: Vec<(usize, u16, u16)> = Vec::new();
    let mut col = lead;

    for (idx, btn) in buttons.iter().enumerate() {
        let raw_w = display_width(btn.key) + display_width(btn.label);
        let btn_w = raw_w.min(usable_w);

        if !cur_row.is_empty() && col + btn_w > right_limit {
            rows.push(std::mem::take(&mut cur_row));
            col = lead;
        }

        cur_row.push((idx, col, btn_w));
        col = col.saturating_add(btn_w);
        if col < right_limit {
            col += 1;
        }
    }

    if !cur_row.is_empty() {
        rows.push(cur_row);
    }
    rows
}

/// Compute exact rows `render_button_bar` needs to fit ALL `buttons` in `width` columns.
pub fn button_bar_rows(width: u16, buttons: &[ActionButton<'_>]) -> u16 {
    let rows = pack_button_rows(width, buttons).len() as u16;
    rows.max(1)
}

/// Render a horizontal (or auto-wrapped multi-row) strip of clickable `[key]Label` buttons
/// and auto-register every hitbox. Uses `pack_button_rows` so zero characters ever clip.
pub fn render_button_bar(
    f: &mut Frame,
    area: Rect,
    buttons: &[ActionButton<'_>],
    label_color: Color,
    hits: &mut HitMap,
) {
    if area.width == 0 || area.height == 0 || buttons.is_empty() {
        return;
    }

    let packed = pack_button_rows(area.width, buttons);
    let max_rows = area.height as usize;
    let mut lines: Vec<Line<'_>> = Vec::with_capacity(packed.len().min(max_rows));

    for (row_idx, row) in packed.into_iter().take(max_rows).enumerate() {
        let y = area.y + row_idx as u16;
        let mut spans: Vec<Span<'_>> = Vec::with_capacity(row.len() * 3 + 1);
        let mut cursor = 0u16;

        for (btn_idx, start_col, btn_w) in row {
            if start_col > cursor {
                spans.push(Span::raw(" ".repeat((start_col - cursor) as usize)));
            }
            let btn = &buttons[btn_idx];
            let key_w = display_width(btn.key);
            let lbl_w = display_width(btn.label);

            hits.push(Rect::new(area.x + start_col, y, btn_w, 1), btn.action);

            if key_w + lbl_w <= btn_w {
                spans.push(Span::styled(
                    btn.key,
                    Style::default()
                        .fg(btn.key_color)
                        .add_modifier(Modifier::BOLD),
                ));
                spans.push(Span::styled(btn.label, Style::default().fg(label_color)));
            } else if key_w < btn_w {
                let avail_lbl = btn_w - key_w;
                spans.push(Span::styled(
                    btn.key,
                    Style::default()
                        .fg(btn.key_color)
                        .add_modifier(Modifier::BOLD),
                ));
                spans.push(Span::styled(
                    truncate_to_width(btn.label, avail_lbl),
                    Style::default().fg(label_color),
                ));
            } else {
                spans.push(Span::styled(
                    truncate_to_width(btn.key, btn_w),
                    Style::default()
                        .fg(btn.key_color)
                        .add_modifier(Modifier::BOLD),
                ));
            }
            cursor = start_col.saturating_add(btn_w);
        }

        lines.push(Line::from(spans));
    }

    f.render_widget(Paragraph::new(lines), area);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_button_rows_never_clips_or_drops_on_mobile_widths() {
        let btns = [
            ActionButton { key: "[k]", label: "关闭", key_color: Color::Yellow, action: UiAction::RamTerm },
            ActionButton { key: "[K]", label: "强关", key_color: Color::Red, action: UiAction::RamKill },
            ActionButton { key: "[z]", label: "休眠", key_color: Color::Blue, action: UiAction::RamFreeze },
            ActionButton { key: "[r]", label: "恢复", key_color: Color::Cyan, action: UiAction::RamResume },
            ActionButton { key: "[a]", label: "全选", key_color: Color::Green, action: UiAction::RamSelectAllVisible },
            ActionButton { key: "[g]", label: "单看", key_color: Color::Cyan, action: UiAction::RamToggleGroup },
            ActionButton { key: "[s]", label: "排序", key_color: Color::Blue, action: UiAction::RamToggleSort },
            ActionButton { key: "[/]", label: "搜索", key_color: Color::Blue, action: UiAction::RamStartFilter },
            ActionButton { key: "[Spc]", label: "勾选", key_color: Color::Green, action: UiAction::RamToggleCheck },
            ActionButton { key: "[R]", label: "全复", key_color: Color::Cyan, action: UiAction::RamResumeAll },
            ActionButton { key: "[Esc]", label: "返回", key_color: Color::Blue, action: UiAction::CloseModal },
        ];

        for width in [30u16, 34, 36, 38, 40, 44, 60, 90] {
            let rows = pack_button_rows(width, &btns);
            assert_eq!(rows.len() as u16, button_bar_rows(width, &btns));
            let total_placed: usize = rows.iter().map(|r| r.len()).sum();
            assert_eq!(total_placed, btns.len(), "dropped button at width {}", width);
            let right_limit = width - 1;
            for row in &rows {
                for &(idx, start, w) in row {
                    let expected_w = display_width(btns[idx].key) + display_width(btns[idx].label);
                    assert_eq!(w, expected_w, "button truncated at width {}", width);
                    assert!(
                        start + w <= right_limit,
                        "button overflowed right margin at width {}: {} + {} > {}",
                        width,
                        start,
                        w,
                        right_limit
                    );
                }
            }
        }
    }
}

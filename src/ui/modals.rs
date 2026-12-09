use crate::state::{format_gib, DevJunkEntry, ProcessEntry, SystemSnapshot};
use crate::ui::cards::{CARD_BG, CARD_BORDER, COLOR_WARN, LINK_BLUE, TEXT_MUTED, TEXT_PRIMARY};
use crate::ui::stacked_chart::{COLOR_BLUE, COLOR_RED, COLOR_TEAL};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Cell, Clear, Padding, Paragraph, Row, Table, TableState};
use ratatui::Frame;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortMode {
    Memory,
    Score,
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

pub fn render_ram_modal(
    f: &mut Frame,
    area: Rect,
    snap: &SystemSnapshot,
    procs: &[ProcessEntry],
    selected: usize,
    sort_mode: SortMode,
    filter: &str,
    filtering: bool,
    status_msg: Option<&str>,
) {
    let popup = centered_rect(90, 84, area);
    f.render_widget(Clear, popup);

    let sort_lbl = match sort_mode {
        SortMode::Memory => "Sort: Memory",
        SortMode::Score => "Sort: Garbage Score",
    };
    let block = Block::default()
        .title(Span::styled(
            format!(" RAM Free Up & Process Manager ({}) ", sort_lbl),
            Style::default()
                .fg(TEXT_PRIMARY)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(LINK_BLUE))
        .style(Style::default().bg(CARD_BG))
        .padding(Padding::horizontal(1));
    let inner = block.inner(popup);
    f.render_widget(block, popup);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(5),
            Constraint::Length(2),
        ])
        .split(inner);

    // Summary header
    let summary = Line::from(vec![
        Span::styled("Used: ", Style::default().fg(TEXT_MUTED)),
        Span::styled(
            format!(
                "{} / {}",
                format_gib(snap.ram.used_bytes),
                format_gib(snap.ram.total_bytes)
            ),
            Style::default().fg(TEXT_PRIMARY).add_modifier(Modifier::BOLD),
        ),
        Span::styled("  App: ", Style::default().fg(TEXT_MUTED)),
        Span::styled(format_gib(snap.ram.app_bytes), Style::default().fg(COLOR_BLUE)),
        Span::styled("  Wired: ", Style::default().fg(TEXT_MUTED)),
        Span::styled(format_gib(snap.ram.wired_bytes), Style::default().fg(COLOR_WARN)),
        Span::styled("  Compressed: ", Style::default().fg(TEXT_MUTED)),
        Span::styled(
            format_gib(snap.ram.compressed_bytes),
            Style::default().fg(COLOR_TEAL),
        ),
        Span::styled("  Swap: ", Style::default().fg(TEXT_MUTED)),
        Span::styled(format_gib(snap.ram.swap_used_bytes), Style::default().fg(COLOR_RED)),
    ]);

    let filter_line = if filtering || !filter.is_empty() {
        Line::from(vec![
            Span::styled("Filter (/): ", Style::default().fg(LINK_BLUE)),
            Span::styled(
                if filtering {
                    format!("{}▏", filter)
                } else {
                    filter.to_string()
                },
                Style::default().fg(TEXT_PRIMARY),
            ),
        ])
    } else if let Some(msg) = status_msg {
        Line::from(Span::styled(msg, Style::default().fg(COLOR_WARN)))
    } else {
        Line::from(Span::styled(
            "Showing current user processes by real physical footprint (ri_phys_footprint)",
            Style::default().fg(TEXT_MUTED),
        ))
    };

    f.render_widget(Paragraph::new(vec![summary, filter_line]), chunks[0]);

    // Process table
    let header = Row::new(vec!["PID", "Process", "RAM", "CPU%", "Score", "Tags"])
        .style(
            Style::default()
                .fg(TEXT_MUTED)
                .add_modifier(Modifier::BOLD),
        )
        .bottom_margin(1);

    let rows: Vec<Row> = procs
        .iter()
        .map(|p| {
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
                TEXT_MUTED
            } else if p.is_frozen {
                COLOR_BLUE
            } else if p.is_orphan {
                COLOR_RED
            } else if p.is_dev {
                COLOR_WARN
            } else {
                TEXT_MUTED
            };

            let score_color = if p.score >= 60 {
                COLOR_RED
            } else if p.score >= 35 {
                COLOR_WARN
            } else {
                TEXT_MUTED
            };

            Row::new(vec![
                Cell::from(format!("{}", p.pid)).style(Style::default().fg(TEXT_MUTED)),
                Cell::from(p.name.as_str()).style(Style::default().fg(TEXT_PRIMARY)),
                Cell::from(format_gib(p.phys_footprint)).style(Style::default().fg(COLOR_BLUE)),
                Cell::from(format!("{:.1}%", p.cpu_pct)).style(Style::default().fg(TEXT_MUTED)),
                Cell::from(format!("{}", p.score)).style(Style::default().fg(score_color)),
                Cell::from(tag_str).style(Style::default().fg(tag_color)),
            ])
        })
        .collect();

    let table = Table::new(
        rows,
        [
            Constraint::Length(7),
            Constraint::Min(18),
            Constraint::Length(9),
            Constraint::Length(7),
            Constraint::Length(6),
            Constraint::Length(18),
        ],
    )
    .header(header)
    .row_highlight_style(
        Style::default()
            .bg(Color::Rgb(46, 56, 76))
            .add_modifier(Modifier::BOLD),
    )
    .highlight_symbol("▶ ");

    let mut tstate = TableState::default();
    if !procs.is_empty() {
        tstate.select(Some(selected.min(procs.len() - 1)));
    }
    f.render_stateful_widget(table, chunks[1], &mut tstate);

    let help = Line::from(vec![
        Span::styled("[↑/↓]", Style::default().fg(LINK_BLUE)),
        Span::styled(" Select  ", Style::default().fg(TEXT_MUTED)),
        Span::styled("[k]", Style::default().fg(COLOR_WARN)),
        Span::styled(" Term  ", Style::default().fg(TEXT_MUTED)),
        Span::styled("[K]", Style::default().fg(COLOR_RED)),
        Span::styled(" ForceKill  ", Style::default().fg(TEXT_MUTED)),
        Span::styled("[z]", Style::default().fg(COLOR_BLUE)),
        Span::styled(" Freeze  ", Style::default().fg(TEXT_MUTED)),
        Span::styled("[r]", Style::default().fg(COLOR_TEAL)),
        Span::styled(" Resume  ", Style::default().fg(TEXT_MUTED)),
        Span::styled("[R]", Style::default().fg(COLOR_TEAL)),
        Span::styled(" ResumeAll  ", Style::default().fg(TEXT_MUTED)),
        Span::styled("[s]", Style::default().fg(LINK_BLUE)),
        Span::styled(" Sort  ", Style::default().fg(TEXT_MUTED)),
        Span::styled("[/]", Style::default().fg(LINK_BLUE)),
        Span::styled(" Filter  ", Style::default().fg(TEXT_MUTED)),
        Span::styled("[Esc]", Style::default().fg(LINK_BLUE)),
        Span::styled(" Close", Style::default().fg(TEXT_MUTED)),
    ]);
    f.render_widget(Paragraph::new(vec![Line::raw(""), help]), chunks[2]);
}

pub fn render_disk_modal(
    f: &mut Frame,
    area: Rect,
    junk: &[DevJunkEntry],
    scanning: bool,
    selected: usize,
) {
    let popup = centered_rect(86, 78, area);
    f.render_widget(Clear, popup);

    let block = Block::default()
        .title(Span::styled(
            " Disk Detail & Developer Cache Scanner ",
            Style::default()
                .fg(TEXT_PRIMARY)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(LINK_BLUE))
        .style(Style::default().bg(CARD_BG))
        .padding(Padding::horizontal(1));
    let inner = block.inner(popup);
    f.render_widget(block, popup);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(5),
            Constraint::Length(1),
        ])
        .split(inner);

    let total_junk: u64 = junk.iter().map(|j| j.size_bytes).sum();
    let header_msg = if scanning {
        "Scanning common dev directories (node_modules, target, .venv, DerivedData)...".to_string()
    } else {
        format!(
            "Found {} dev cache folders totaling {} (read-only view; press [r] to rescan)",
            junk.len(),
            format_gib(total_junk)
        )
    };
    f.render_widget(
        Paragraph::new(Span::styled(header_msg, Style::default().fg(TEXT_MUTED))),
        chunks[0],
    );

    let header = Row::new(vec!["Size", "Type", "Path"]).style(
        Style::default()
            .fg(TEXT_MUTED)
            .add_modifier(Modifier::BOLD),
    );
    let rows: Vec<Row> = junk
        .iter()
        .map(|j| {
            Row::new(vec![
                Cell::from(format_gib(j.size_bytes)).style(Style::default().fg(COLOR_BLUE)),
                Cell::from(j.kind.as_str()).style(Style::default().fg(COLOR_WARN)),
                Cell::from(j.path.as_str()).style(Style::default().fg(TEXT_PRIMARY)),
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
    .row_highlight_style(Style::default().bg(Color::Rgb(46, 56, 76)));

    let mut tstate = TableState::default();
    if !junk.is_empty() {
        tstate.select(Some(selected.min(junk.len() - 1)));
    }
    f.render_stateful_widget(table, chunks[1], &mut tstate);

    let footer = Line::from(vec![
        Span::styled("[↑/↓]", Style::default().fg(LINK_BLUE)),
        Span::styled(" Scroll  ", Style::default().fg(TEXT_MUTED)),
        Span::styled("[r]", Style::default().fg(LINK_BLUE)),
        Span::styled(" Rescan  ", Style::default().fg(TEXT_MUTED)),
        Span::styled("[Esc]", Style::default().fg(LINK_BLUE)),
        Span::styled(" Close", Style::default().fg(TEXT_MUTED)),
    ]);
    f.render_widget(Paragraph::new(footer), chunks[2]);
}

pub fn render_net_modal(f: &mut Frame, area: Rect, snap: &SystemSnapshot) {
    let popup = centered_rect(76, 64, area);
    f.render_widget(Clear, popup);

    let block = Block::default()
        .title(Span::styled(
            " Network Interfaces Detail ",
            Style::default()
                .fg(TEXT_PRIMARY)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(CARD_BORDER))
        .style(Style::default().bg(CARD_BG))
        .padding(Padding::horizontal(1));
    let inner = block.inner(popup);
    f.render_widget(block, popup);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(4), Constraint::Length(1)])
        .split(inner);

    let header = Row::new(vec!["Interface", "IPv4", "Total RX", "Total TX", "State"]).style(
        Style::default()
            .fg(TEXT_MUTED)
            .add_modifier(Modifier::BOLD),
    );
    let rows: Vec<Row> = snap
        .net
        .interfaces
        .iter()
        .map(|i| {
            Row::new(vec![
                Cell::from(i.name.as_str()).style(Style::default().fg(TEXT_PRIMARY)),
                Cell::from(i.ipv4.as_deref().unwrap_or("-")).style(Style::default().fg(LINK_BLUE)),
                Cell::from(format_gib(i.rx_bytes)).style(Style::default().fg(COLOR_TEAL)),
                Cell::from(format_gib(i.tx_bytes)).style(Style::default().fg(COLOR_BLUE)),
                Cell::from(if i.is_up { "UP" } else { "DOWN" }).style(Style::default().fg(
                    if i.is_up { COLOR_TEAL } else { TEXT_MUTED },
                )),
            ])
        })
        .collect();

    let table = Table::new(
        rows,
        [
            Constraint::Length(12),
            Constraint::Length(17),
            Constraint::Length(12),
            Constraint::Length(12),
            Constraint::Length(6),
        ],
    )
    .header(header);

    f.render_widget(table, chunks[0]);
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("[Esc]", Style::default().fg(LINK_BLUE)),
            Span::styled(" Close", Style::default().fg(TEXT_MUTED)),
        ])),
        chunks[1],
    );
}

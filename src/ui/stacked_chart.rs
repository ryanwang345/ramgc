use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::widgets::Widget;

const MAX_PX_W: usize = 512;

/// Braille dot bit masks indexed by [col: 0..2][row: 0..4] (top to bottom)
const BRAILLE_DOTS: [[u8; 4]; 2] = [
    [0x01, 0x02, 0x04, 0x40],
    [0x08, 0x10, 0x20, 0x80],
];

/// Zero-allocation Unicode Braille stacked area chart (2 or 3 stacked percentage layers)
/// with a subtle 50% horizontal reference dotted guide.
pub struct StackedAreaChart<'a> {
    pub data: &'a [(f32, f32, f32)],
    pub colors: [Color; 3],
    pub bg: Color,
    pub gridline: Color,
}

impl<'a> Widget for StackedAreaChart<'a> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width == 0 || area.height == 0 {
            return;
        }

        let px_w = ((area.width as usize) * 2).min(MAX_PX_W);
        let px_h = (area.height as usize) * 4;
        let n = self.data.len();
        if n == 0 || px_w == 0 || px_h == 0 {
            return;
        }

        // Stack-allocated column heights — zero heap allocations per frame
        let mut l1_cols = [0u16; MAX_PX_W];
        let mut l2_cols = [0u16; MAX_PX_W];
        let mut l3_cols = [0u16; MAX_PX_W];

        for x in 0..px_w {
            let idx = if px_w <= 1 {
                n - 1
            } else {
                (x * (n - 1)) / (px_w - 1)
            };
            let (a, b, c) = self.data[idx];
            let s1 = a.clamp(0.0, 100.0);
            let s2 = (s1 + b.max(0.0)).min(100.0);
            let s3 = (s2 + c.max(0.0)).min(100.0);

            l1_cols[x] = ((s1 / 100.0) * px_h as f32).round() as u16;
            l2_cols[x] = ((s2 / 100.0) * px_h as f32).round() as u16;
            l3_cols[x] = ((s3 / 100.0) * px_h as f32).round() as u16;
        }

        let mid_row = area.height as usize / 2;

        for cy in 0..area.height as usize {
            for cx in 0..(px_w / 2) {
                let mut mask: u8 = 0;
                let mut top_layer: Option<usize> = None;

                for dx in 0..2 {
                    let px = cx * 2 + dx;
                    let h1 = l1_cols[px] as usize;
                    let h2 = l2_cols[px] as usize;
                    let h3 = l3_cols[px] as usize;

                    for dy in 0..4 {
                        let py_from_top = cy * 4 + dy;
                        let py_from_bottom = px_h - 1 - py_from_top;

                        if py_from_bottom < h3 {
                            mask |= BRAILLE_DOTS[dx][dy];
                            let layer = if py_from_bottom < h1 {
                                0
                            } else if py_from_bottom < h2 {
                                1
                            } else {
                                2
                            };
                            top_layer = Some(match top_layer {
                                Some(prev) => prev.max(layer),
                                None => layer,
                            });
                        }
                    }
                }

                let cell = &mut buf[(area.x + cx as u16, area.y + cy as u16)];
                if mask == 0 {
                    // Subtle 50% dotted guideline on empty cells
                    if area.height >= 4 && cy == mid_row && cx % 2 == 0 {
                        cell.set_char('·').set_fg(self.gridline).set_bg(self.bg);
                    } else {
                        cell.set_char(' ').set_bg(self.bg);
                    }
                } else {
                    let ch = char::from_u32(0x2800 + mask as u32).unwrap_or('⣿');
                    let fg = self.colors[top_layer.unwrap_or(0)];
                    cell.set_char(ch).set_fg(fg).set_bg(self.bg);
                }
            }
        }
    }
}

/// High-resolution single-series Braille filled area chart for Windows Task Manager-style
/// per-core CPU history cells (`0..=100%`, oldest on left -> newest on right).
pub struct CoreHistoryChart<'a> {
    pub data: &'a [f32],
    pub fg: Color,
    pub bg: Color,
    pub gridline: Color,
}

impl<'a> Widget for CoreHistoryChart<'a> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width == 0 || area.height == 0 || self.data.is_empty() {
            return;
        }
        let px_w = ((area.width as usize) * 2).min(MAX_PX_W);
        let px_h = (area.height as usize) * 4;
        let n = self.data.len();

        let mut cols = [0u16; MAX_PX_W];
        for x in 0..px_w {
            let idx = if px_w <= 1 {
                n - 1
            } else {
                (x * (n - 1)) / (px_w - 1)
            };
            let v = self.data[idx].clamp(0.0, 100.0);
            let h = ((v / 100.0) * px_h as f32).round() as u16;
            cols[x] = if v >= 1.0 { h.max(1) } else { 0 };
        }

        let mid_row = area.height as usize / 2;
        for cy in 0..area.height as usize {
            for cx in 0..(px_w / 2) {
                let mut mask: u8 = 0;
                for dx in 0..2 {
                    let h = cols[cx * 2 + dx] as usize;
                    for dy in 0..4 {
                        let py_from_bottom = px_h - 1 - (cy * 4 + dy);
                        if py_from_bottom < h {
                            mask |= BRAILLE_DOTS[dx][dy];
                        }
                    }
                }
                let cell = &mut buf[(area.x + cx as u16, area.y + cy as u16)];
                if mask == 0 {
                    if area.height >= 2 && cy == mid_row && cx % 2 == 0 {
                        cell.set_char('·').set_fg(self.gridline).set_bg(self.bg);
                    } else {
                        cell.set_char(' ').set_bg(self.bg);
                    }
                } else {
                    let ch = char::from_u32(0x2800 + mask as u32).unwrap_or('⣿');
                    cell.set_char(ch).set_fg(self.fg).set_bg(self.bg);
                }
            }
        }
    }
}

/// Seamless solid-background segmented progress bar (up to 16 colored segments on a track).
/// Uses pure terminal cell background fills (`' '` + `bg`) instead of Unicode block/sub-block
/// glyphs (`█`, `▏`..`▉`) so mobile SSH clients (iOS/Android) and HiDPI fonts never render
/// vertical hairline seams, broken gaps, or mismatched glyph heights between cells.
pub struct SegmentedBar<'a> {
    /// Each segment is (fraction 0..=1, color). Fractions are laid out left-to-right.
    pub segments: &'a [(f64, Color)],
    pub track: Color,
}

impl<'a> Widget for SegmentedBar<'a> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width == 0 || area.height == 0 {
            return;
        }
        let w = area.width as usize;

        // Compute contiguous integer cell end positions on the stack (max 16 segments).
        // Anchor the total filled width exactly to `sum(fractions) * w` so the used/free boundary
        // is always mathematically accurate even when small categories are present.
        let total_frac: f64 = self
            .segments
            .iter()
            .take(16)
            .filter(|(f, _)| f.is_finite() && *f > 0.0)
            .map(|(f, _)| *f)
            .sum();
        let target_filled = (total_frac.clamp(0.0, 1.0) * w as f64).round() as usize;

        let mut ends = [(0usize, Color::Reset); 16];
        let mut seg_count = 0usize;
        let mut acc = 0.0f64;
        let mut prev_end = 0usize;

        for &(frac, color) in self.segments.iter().take(16) {
            if !frac.is_finite() || frac <= 0.0 {
                continue;
            }
            acc = (acc + frac).clamp(0.0, 1.0);
            let mut end_col = ((acc * w as f64).round() as usize).min(target_filled.max(1).min(w));
            // Preserve 1-cell visibility for real non-zero segments (>= 0.5%) without overshooting total
            if end_col == prev_end && frac >= 0.005 && prev_end < target_filled {
                end_col = prev_end + 1;
            }
            if end_col > prev_end {
                ends[seg_count] = (end_col, color);
                seg_count += 1;
                prev_end = end_col;
            }
        }
        // Snap the last rendered segment cleanly to target_filled so used/free never drifts
        if seg_count > 0 && target_filled > ends[seg_count - 1].0 {
            ends[seg_count - 1].0 = target_filled.min(w);
        }

        for cy in area.y..area.y + area.height {
            let mut seg_idx = 0usize;
            for cx in 0..w {
                while seg_idx < seg_count && cx >= ends[seg_idx].0 {
                    seg_idx += 1;
                }
                let bg = if seg_idx < seg_count {
                    ends[seg_idx].1
                } else {
                    self.track
                };
                let cell = &mut buf[(area.x + cx as u16, cy)];
                cell.reset();
                cell.set_char(' ').set_bg(bg);
            }
        }
    }
}

/// Compact dual-channel Braille sparkline for real-time Network Download (blue) / Upload (teal).
pub struct NetSparkline<'a> {
    pub data: &'a [(f64, f64)],
    pub down_color: Color,
    pub up_color: Color,
    pub bg: Color,
}

impl<'a> Widget for NetSparkline<'a> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width == 0 || area.height == 0 || self.data.is_empty() {
            return;
        }
        let px_w = ((area.width as usize) * 2).min(MAX_PX_W);
        let px_h = (area.height as usize) * 4;
        let n = self.data.len();

        // Dynamic auto-scaling peak (minimum 8 KB/s floor so idle noise doesn't jump to 100%)
        let mut peak = 8.0 * 1024.0;
        for &(d, u) in self.data {
            if d > peak {
                peak = d;
            }
            if u > peak {
                peak = u;
            }
        }

        let mut down_h = [0u16; MAX_PX_W];
        let mut up_h = [0u16; MAX_PX_W];
        for x in 0..px_w {
            let idx = if px_w <= 1 {
                n - 1
            } else {
                (x * (n - 1)) / (px_w - 1)
            };
            let (d, u) = self.data[idx];
            let dh = ((d / peak).clamp(0.0, 1.0) * px_h as f64).round() as u16;
            let uh = ((u / peak).clamp(0.0, 1.0) * px_h as f64).round() as u16;
            down_h[x] = if d >= 128.0 { dh.max(1) } else { 0 };
            up_h[x] = if u >= 128.0 { uh.max(1) } else { 0 };
        }

        for cy in 0..area.height as usize {
            for cx in 0..(px_w / 2) {
                let mut mask: u8 = 0;
                let mut down_dots = 0u8;
                let mut up_dots = 0u8;

                for dx in 0..2 {
                    let px = cx * 2 + dx;
                    let dh = down_h[px] as usize;
                    let uh = up_h[px] as usize;
                    for dy in 0..4 {
                        let py_from_bottom = px_h - 1 - (cy * 4 + dy);
                        let is_d = py_from_bottom < dh;
                        let is_u = py_from_bottom < uh;
                        if is_d || is_u {
                            mask |= BRAILLE_DOTS[dx][dy];
                            if is_d {
                                down_dots += 1;
                            }
                            if is_u {
                                up_dots += 1;
                            }
                        }
                    }
                }

                let cell = &mut buf[(area.x + cx as u16, area.y + cy as u16)];
                if mask == 0 {
                    cell.set_char(' ').set_bg(self.bg);
                } else {
                    let ch = char::from_u32(0x2800 + mask as u32).unwrap_or('⣀');
                    let fg = if up_dots > down_dots {
                        self.up_color
                    } else {
                        self.down_color
                    };
                    cell.set_char(ch).set_fg(fg).set_bg(self.bg);
                }
            }
        }
    }
}

/// High-resolution dual-series Unicode Braille waveform chart (`2x4` sub-cell dot matrix)
/// for real-time Download/Upload throughput with auto-scaling peak and 50% dotted reference guide.
pub struct DualSeriesBrailleChart<'a> {
    pub data: &'a [(f64, f64)],
    pub min_scale: f64,
    pub visible_floor: f64,
    pub primary_color: Color,
    pub secondary_color: Color,
    pub bg: Color,
    pub gridline: Color,
}

impl<'a> Widget for DualSeriesBrailleChart<'a> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width == 0 || area.height == 0 || self.data.is_empty() {
            return;
        }
        let px_w = ((area.width as usize) * 2).min(MAX_PX_W);
        let px_h = (area.height as usize) * 4;
        let n = self.data.len();

        let mut peak = self.min_scale.max(1.0);
        for &(a, b) in self.data {
            if a > peak {
                peak = a;
            }
            if b > peak {
                peak = b;
            }
        }

        let mut p_cols = [0u16; MAX_PX_W];
        let mut s_cols = [0u16; MAX_PX_W];
        for x in 0..px_w {
            let idx = if px_w <= 1 {
                n - 1
            } else {
                (x * (n - 1)) / (px_w - 1)
            };
            let (a, b) = self.data[idx];
            let ph = ((a / peak).clamp(0.0, 1.0) * px_h as f64).round() as u16;
            let sh = ((b / peak).clamp(0.0, 1.0) * px_h as f64).round() as u16;
            p_cols[x] = if a >= self.visible_floor { ph.max(1) } else { 0 };
            s_cols[x] = if b >= self.visible_floor { sh.max(1) } else { 0 };
        }

        let mid_row = area.height as usize / 2;
        for cy in 0..area.height as usize {
            for cx in 0..(px_w / 2) {
                let mut mask: u8 = 0;
                let mut p_top = 0u8;
                let mut s_top = 0u8;

                for dx in 0..2 {
                    let px = cx * 2 + dx;
                    let ph = p_cols[px] as usize;
                    let sh = s_cols[px] as usize;
                    for dy in 0..4 {
                        let py_from_bottom = px_h - 1 - (cy * 4 + dy);
                        let in_p = py_from_bottom < ph;
                        let in_s = py_from_bottom < sh;
                        if in_p || in_s {
                            mask |= BRAILLE_DOTS[dx][dy];
                            // Highlight the upper/distinct series at this row so neither series hides the other
                            if in_s && (!in_p || sh <= ph) {
                                s_top += 1;
                            } else {
                                p_top += 1;
                            }
                        }
                    }
                }

                let cell = &mut buf[(area.x + cx as u16, area.y + cy as u16)];
                if mask == 0 {
                    if area.height >= 2 && cy == mid_row && cx % 2 == 0 {
                        cell.set_char('·').set_fg(self.gridline).set_bg(self.bg);
                    } else {
                        cell.set_char(' ').set_bg(self.bg);
                    }
                } else {
                    let ch = char::from_u32(0x2800 + mask as u32).unwrap_or('⣿');
                    let fg = if s_top > p_top {
                        self.secondary_color
                    } else {
                        self.primary_color
                    };
                    cell.set_char(ch).set_fg(fg).set_bg(self.bg);
                }
            }
        }
    }
}

/// Dual-hop network ping latency (`(gateway_ms, wan_ms)`) Braille waveform chart:
/// - `> 0.0`: measured RTT in milliseconds (Gateway in `gw_color`, WAN in `wan_color`)
/// - `< 0.0`: timeout / packet drop rendered with vivid `loss_color` spike markers
/// - `== 0.0`: unprobed history slot
pub struct LatencyBrailleChart<'a> {
    pub data: &'a [(f32, f32)],
    pub gw_color: Color,
    pub wan_color: Color,
    pub loss_color: Color,
    pub bg: Color,
    pub gridline: Color,
}

impl<'a> Widget for LatencyBrailleChart<'a> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width == 0 || area.height == 0 || self.data.is_empty() {
            return;
        }
        let px_w = ((area.width as usize) * 2).min(MAX_PX_W);
        let px_h = (area.height as usize) * 4;
        let n = self.data.len();

        // Keep at least a 30ms ceiling so healthy 2ms LAN / 20ms WAN traces sit at natural heights
        let mut peak_ms = 30.0f32;
        for &(gw, wan) in self.data {
            if gw > peak_ms {
                peak_ms = gw;
            }
            if wan > peak_ms {
                peak_ms = wan;
            }
        }

        let mut gw_cols = [0u16; MAX_PX_W];
        let mut wan_cols = [0u16; MAX_PX_W];
        let mut loss_cols = [false; MAX_PX_W];
        for x in 0..px_w {
            let idx = if px_w <= 1 {
                n - 1
            } else {
                (x * (n - 1)) / (px_w - 1)
            };
            let (gw, wan) = self.data[idx];
            if gw < 0.0 || wan < 0.0 {
                loss_cols[x] = true;
            }
            if gw > 0.0 {
                let h = ((gw / peak_ms).clamp(0.0, 1.0) * px_h as f32).round() as u16;
                gw_cols[x] = h.max(1);
            }
            if wan > 0.0 {
                let h = ((wan / peak_ms).clamp(0.0, 1.0) * px_h as f32).round() as u16;
                wan_cols[x] = h.max(1);
            }
        }

        let mid_row = area.height as usize / 2;
        for cy in 0..area.height as usize {
            for cx in 0..(px_w / 2) {
                let mut mask: u8 = 0;
                let mut gw_dots = 0u8;
                let mut wan_dots = 0u8;
                let mut has_loss = false;

                for dx in 0..2 {
                    let px = cx * 2 + dx;
                    if loss_cols[px] {
                        has_loss = true;
                        // Dotted vertical drop marker on even vertical dots
                        mask |= BRAILLE_DOTS[dx][0] | BRAILLE_DOTS[dx][2];
                        continue;
                    }
                    let gh = gw_cols[px] as usize;
                    let wh = wan_cols[px] as usize;
                    for dy in 0..4 {
                        let py_from_bottom = px_h - 1 - (cy * 4 + dy);
                        let in_g = py_from_bottom < gh;
                        let in_w = py_from_bottom < wh;
                        if in_g || in_w {
                            mask |= BRAILLE_DOTS[dx][dy];
                            if in_g {
                                gw_dots += 1;
                            } else {
                                wan_dots += 1;
                            }
                        }
                    }
                }

                let cell = &mut buf[(area.x + cx as u16, area.y + cy as u16)];
                if has_loss && cy == 0 {
                    cell.set_char('×').set_fg(self.loss_color).set_bg(self.bg);
                } else if mask == 0 {
                    if area.height >= 2 && cy == mid_row && cx % 2 == 0 {
                        cell.set_char('·').set_fg(self.gridline).set_bg(self.bg);
                    } else {
                        cell.set_char(' ').set_bg(self.bg);
                    }
                } else {
                    let ch = char::from_u32(0x2800 + mask as u32).unwrap_or('⣿');
                    let fg = if has_loss {
                        self.loss_color
                    } else if gw_dots >= wan_dots && gw_dots > 0 {
                        self.gw_color
                    } else {
                        self.wan_color
                    };
                    cell.set_char(ch).set_fg(fg).set_bg(self.bg);
                }
            }
        }
    }
}

/// Live Wi-Fi RF signal strength (`-90 dBm` .. `-35 dBm`) Braille waveform chart,
/// dynamically colored per column by dBm quality tier.
pub struct WifiSignalChart<'a> {
    pub data: &'a [i16],
    pub fallback_dbm: Option<i32>,
    pub excellent_color: Color,
    pub good_color: Color,
    pub fair_color: Color,
    pub weak_color: Color,
    pub bg: Color,
    pub gridline: Color,
}

impl<'a> Widget for WifiSignalChart<'a> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width == 0 || area.height == 0 || self.data.is_empty() {
            return;
        }
        let px_w = ((area.width as usize) * 2).min(MAX_PX_W);
        let px_h = (area.height as usize) * 4;
        let n = self.data.len();
        let any_history = self.data.iter().any(|&v| v < 0);

        let mut cols = [0u16; MAX_PX_W];
        let mut dbms = [0i16; MAX_PX_W];
        for x in 0..px_w {
            let idx = if px_w <= 1 {
                n - 1
            } else {
                (x * (n - 1)) / (px_w - 1)
            };
            let raw = if any_history {
                self.data[idx]
            } else if let Some(fb) = self.fallback_dbm {
                // Seed rightmost columns on frame 1 before periodic history fills
                if x + 6 >= px_w {
                    fb.clamp(-100, -20) as i16
                } else {
                    0
                }
            } else {
                0
            };
            dbms[x] = raw;
            if raw < 0 {
                let ratio = ((raw as f32 + 90.0) / 55.0).clamp(0.04, 1.0);
                cols[x] = ((ratio * px_h as f32).round() as u16).max(1);
            }
        }

        let mid_row = area.height as usize / 2;
        for cy in 0..area.height as usize {
            for cx in 0..(px_w / 2) {
                let mut mask: u8 = 0;
                let mut col_dbm: i16 = 0;
                for dx in 0..2 {
                    let px = cx * 2 + dx;
                    let h = cols[px] as usize;
                    if dbms[px] < 0 {
                        col_dbm = if col_dbm < 0 {
                            col_dbm.min(dbms[px])
                        } else {
                            dbms[px]
                        };
                    }
                    for dy in 0..4 {
                        let py_from_bottom = px_h - 1 - (cy * 4 + dy);
                        if py_from_bottom < h {
                            mask |= BRAILLE_DOTS[dx][dy];
                        }
                    }
                }

                let cell = &mut buf[(area.x + cx as u16, area.y + cy as u16)];
                if mask == 0 {
                    if area.height >= 2 && cy == mid_row && cx % 2 == 0 {
                        cell.set_char('·').set_fg(self.gridline).set_bg(self.bg);
                    } else {
                        cell.set_char(' ').set_bg(self.bg);
                    }
                } else {
                    let ch = char::from_u32(0x2800 + mask as u32).unwrap_or('⣿');
                    let fg = if col_dbm >= -55 {
                        self.excellent_color
                    } else if col_dbm >= -70 {
                        self.good_color
                    } else if col_dbm >= -80 {
                        self.fair_color
                    } else {
                        self.weak_color
                    };
                    cell.set_char(ch).set_fg(fg).set_bg(self.bg);
                }
            }
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segmented_bar_uses_seamless_solid_cells_without_gaps() {
        let track = Color::Rgb(54, 54, 62);
        let c1 = Color::Rgb(66, 158, 255);
        let c2 = Color::Rgb(245, 194, 66);
        let c3 = Color::Rgb(50, 197, 182);

        let area = Rect::new(0, 0, 40, 1);
        let mut buf = Buffer::empty(area);
        let bar = SegmentedBar {
            segments: &[(0.45, c1), (0.18, c2), (0.12, c3)],
            track,
        };
        bar.render(area, &mut buf);

        let mut seen_track = false;
        let mut counts = (0usize, 0usize, 0usize, 0usize);
        for x in 0..40 {
            let cell = &buf[(x, 0)];
            // Must use pure space + background fill (never font-dependent █/▏..▉ glyphs)
            assert_eq!(cell.symbol(), " ");
            if cell.bg == track {
                seen_track = true;
                counts.3 += 1;
            } else {
                // Once track starts, filled segments must never reappear (zero gaps)
                assert!(!seen_track, "gap detected in SegmentedBar at col {}", x);
                if cell.bg == c1 {
                    counts.0 += 1;
                } else if cell.bg == c2 {
                    counts.1 += 1;
                } else if cell.bg == c3 {
                    counts.2 += 1;
                } else {
                    panic!("unexpected color {:?} at col {}", cell.bg, x);
                }
            }
        }
        assert!(counts.0 > 0 && counts.1 > 0 && counts.2 > 0 && counts.3 > 0);
        assert_eq!(counts.0 + counts.1 + counts.2 + counts.3, 40);
    }

    #[test]
    fn segmented_bar_renders_more_than_four_segments_accurately() {
        let track = Color::Rgb(30, 30, 36);
        let area = Rect::new(0, 0, 100, 1);
        let mut buf = Buffer::empty(area);
        let segs = [
            (0.20, Color::Rgb(255, 99, 106)),
            (0.05, Color::Rgb(255, 198, 66)),
            (0.03, Color::Rgb(92, 168, 255)),
            (0.02, Color::Rgb(102, 204, 255)),
            (0.02, Color::Rgb(72, 148, 255)),
            (0.07, Color::Rgb(156, 166, 184)),
            (0.20, Color::Rgb(108, 118, 138)),
        ];
        // Total = 0.59 -> 59 filled cells, 41 track cells
        SegmentedBar {
            segments: &segs,
            track,
        }
        .render(area, &mut buf);

        let filled = (0..100).filter(|&x| buf[(x, 0)].bg != track).count();
        assert_eq!(filled, 59, "expected 59% filled, got {}%", filled);
    }

    #[test]
    fn network_braille_charts_render_waveforms_and_loss_markers() {
        let area = Rect::new(0, 0, 30, 4);
        let bg = Color::Rgb(20, 24, 34);
        let grid = Color::Rgb(60, 68, 86);

        // 1. DualSeriesBrailleChart renders Braille dots for download & upload
        let mut buf = Buffer::empty(area);
        let mut tp_data = [(0.0, 0.0); 60];
        tp_data[58] = (2_400_000.0, 320_000.0);
        tp_data[59] = (4_800_000.0, 900_000.0);
        DualSeriesBrailleChart {
            data: &tp_data,
            min_scale: 16.0 * 1024.0,
            visible_floor: 128.0,
            primary_color: Color::Rgb(80, 160, 255),
            secondary_color: Color::Rgb(50, 210, 190),
            bg,
            gridline: grid,
        }
        .render(area, &mut buf);
        let has_braille = (0..area.width).any(|x| {
            (0..area.height).any(|y| {
                buf[(x, y)]
                    .symbol()
                    .chars()
                    .next()
                    .map(|c| ('\u{2801}'..='\u{28FF}').contains(&c))
                    .unwrap_or(false)
            })
        });
        assert!(has_braille, "DualSeriesBrailleChart should render Braille dots");

        // 2. LatencyBrailleChart renders RTT dots and '×' packet-loss marker
        let mut lbuf = Buffer::empty(area);
        let mut lat_data = [(0.0f32, 0.0f32); 60];
        lat_data[30] = (-1.0, -1.0); // timeout
        lat_data[58] = (2.4, 19.8);
        lat_data[59] = (2.7, 21.5);
        LatencyBrailleChart {
            data: &lat_data,
            gw_color: Color::Rgb(50, 210, 190),
            wan_color: Color::Rgb(245, 194, 66),
            loss_color: Color::Rgb(255, 90, 95),
            bg,
            gridline: grid,
        }
        .render(area, &mut lbuf);
        let has_loss_mark = (0..area.width).any(|x| lbuf[(x, 0)].symbol() == "×");
        assert!(has_loss_mark, "LatencyBrailleChart should mark packet loss with ×");

        // 3. WifiSignalChart renders RSSI curve cleanly
        let mut wbuf = Buffer::empty(area);
        let mut rssi = [0i16; 60];
        rssi[57] = -49;
        rssi[58] = -47;
        rssi[59] = -46;
        WifiSignalChart {
            data: &rssi,
            fallback_dbm: Some(-47),
            excellent_color: Color::Green,
            good_color: Color::Cyan,
            fair_color: Color::Yellow,
            weak_color: Color::Red,
            bg,
            gridline: grid,
        }
        .render(area, &mut wbuf);
        let has_wifi_braille = (0..area.width).any(|x| {
            (0..area.height).any(|y| {
                wbuf[(x, y)]
                    .symbol()
                    .chars()
                    .next()
                    .map(|c| ('\u{2801}'..='\u{28FF}').contains(&c))
                    .unwrap_or(false)
            })
        });
        assert!(has_wifi_braille, "WifiSignalChart should render RSSI Braille dots");
    }
}

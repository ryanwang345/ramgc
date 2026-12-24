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
            down_h[x] = ((d / peak).clamp(0.0, 1.0) * px_h as f64).round() as u16;
            up_h[x] = ((u / peak).clamp(0.0, 1.0) * px_h as f64).round() as u16;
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
}

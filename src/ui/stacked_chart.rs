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

/// 8-step sub-character horizontal block characters for ultra-smooth progress bars
const SUB_BLOCKS: [char; 9] = [' ', '▏', '▎', '▍', '▌', '▋', '▊', '▉', '█'];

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

/// Smooth 8-level sub-character segmented progress bar (up to 3 colored segments on a track).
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
        let total_sub = w * 8;

        // Compute cumulative sub-pixel end positions on the stack (max 4 segments)
        let mut ends = [(0usize, Color::Reset); 4];
        let mut seg_count = 0usize;
        let mut acc = 0.0f64;
        for &(frac, color) in self.segments.iter().take(4) {
            if frac <= 0.0 {
                continue;
            }
            acc = (acc + frac).clamp(0.0, 1.0);
            ends[seg_count] = ((acc * total_sub as f64).round() as usize, color);
            seg_count += 1;
        }

        let y = area.y;
        for cx in 0..w {
            let cell_start = cx * 8;
            let cell_end = cell_start + 8;
            let cell = &mut buf[(area.x + cx as u16, y)];

            // Find the first segment that covers past `cell_start`
            let mut drawn = false;
            for i in 0..seg_count {
                let (seg_end, seg_color) = ends[i];
                if seg_end <= cell_start {
                    continue;
                }
                if seg_end >= cell_end {
                    cell.set_char('█').set_fg(seg_color).set_bg(self.track);
                } else {
                    let partial = (seg_end - cell_start).min(8);
                    // Background is the next segment's color if one exists immediately after, else track
                    let next_bg = if i + 1 < seg_count && ends[i + 1].0 > seg_end {
                        ends[i + 1].1
                    } else {
                        self.track
                    };
                    cell.set_char(SUB_BLOCKS[partial])
                        .set_fg(seg_color)
                        .set_bg(next_bg);
                }
                drawn = true;
                break;
            }
            if !drawn {
                cell.set_char(' ').set_bg(self.track);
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

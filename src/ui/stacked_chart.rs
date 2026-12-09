use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::widgets::Widget;

pub const CHART_BG: Color = Color::Rgb(36, 36, 40);
pub const COLOR_BLUE: Color = Color::Rgb(66, 158, 255);
pub const COLOR_RED: Color = Color::Rgb(242, 76, 107);
pub const COLOR_TEAL: Color = Color::Rgb(50, 197, 182);

/// Braille dot bit masks indexed by [col: 0..2][row: 0..4] (top to bottom)
const BRAILLE_DOTS: [[u8; 4]; 2] = [
    [0x01, 0x02, 0x04, 0x40],
    [0x08, 0x10, 0x20, 0x80],
];

/// High-resolution Unicode Braille stacked area chart (2 or 3 stacked percentage layers).
pub struct StackedAreaChart<'a> {
    /// Each slice entry is (layer1_pct, layer2_pct, layer3_pct), each in 0..=100.
    pub data: &'a [(f32, f32, f32)],
    pub colors: [Color; 3],
    pub bg: Color,
}

impl<'a> Widget for StackedAreaChart<'a> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width == 0 || area.height == 0 {
            return;
        }

        let px_w = (area.width as usize) * 2;
        let px_h = (area.height as usize) * 4;
        let n = self.data.len();
        if n == 0 || px_w == 0 || px_h == 0 {
            return;
        }

        // Pre-sample layers for each horizontal subpixel column
        let mut l1_cols = vec![0usize; px_w];
        let mut l2_cols = vec![0usize; px_w];
        let mut l3_cols = vec![0usize; px_w];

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

            l1_cols[x] = ((s1 / 100.0) * px_h as f32).round() as usize;
            l2_cols[x] = ((s2 / 100.0) * px_h as f32).round() as usize;
            l3_cols[x] = ((s3 / 100.0) * px_h as f32).round() as usize;
        }

        for cy in 0..area.height as usize {
            for cx in 0..area.width as usize {
                let mut mask: u8 = 0;
                let mut top_layer: Option<usize> = None;

                for dx in 0..2 {
                    let px = cx * 2 + dx;
                    let h1 = l1_cols[px];
                    let h2 = l2_cols[px];
                    let h3 = l3_cols[px];

                    for dy in 0..4 {
                        // Subpixel y from bottom (0 = bottom row, px_h - 1 = top row)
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
                            // Use the highest layer present in this cell for crisp stacked boundary
                            top_layer = Some(match top_layer {
                                Some(prev) => prev.max(layer),
                                None => layer,
                            });
                        }
                    }
                }

                let cell = &mut buf[(area.x + cx as u16, area.y + cy as u16)];
                if mask == 0 {
                    cell.set_char(' ').set_bg(self.bg);
                } else {
                    let ch = char::from_u32(0x2800 + mask as u32).unwrap_or('⣿');
                    let fg = self.colors[top_layer.unwrap_or(0)];
                    cell.set_char(ch).set_fg(fg).set_bg(self.bg);
                }
            }
        }
    }
}

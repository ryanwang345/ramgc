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

/// Interpolate a slice of non-negative `f64` samples smoothly across `0..px_w` dot columns,
/// returning `None` for columns below `visible_floor` when `only_above_floor` is used.
fn resample_f64_curve(
    values: impl Fn(usize) -> f64,
    n: usize,
    px_w: usize,
    px_h: usize,
    peak: f64,
    visible_floor: f64,
    out_y: &mut [i16; MAX_PX_W],
) {
    out_y[..px_w].fill(-1);
    if n == 0 || px_w == 0 || px_h == 0 {
        return;
    }
    let max_y = (px_h - 1) as f64;
    for x in 0..px_w {
        let pos = if px_w <= 1 || n <= 1 {
            (n - 1) as f64
        } else {
            (x as f64 * (n - 1) as f64) / (px_w - 1) as f64
        };
        let i0 = (pos.floor() as usize).min(n - 1);
        let i1 = (i0 + 1).min(n - 1);
        let frac = pos - i0 as f64;
        let v0 = values(i0).max(0.0);
        let v1 = values(i1).max(0.0);
        let v = v0 + (v1 - v0) * frac;
        if v >= visible_floor {
            let py = ((v / peak).clamp(0.0, 1.0) * max_y).round() as i16;
            out_y[x] = py.clamp(0, (px_h - 1) as i16);
        }
    }
}

/// Compute inclusive vertical `[lo, hi]` dot range at column `x` so adjacent curve points
/// connect smoothly without gaps or detached dots.
#[inline]
fn connected_stroke_span(ys: &[i16], x: usize, px_h: usize, bold: bool) -> Option<(usize, usize)> {
    let cur = ys[x];
    if cur < 0 {
        return None;
    }
    let cur_u = cur as usize;
    let prev = if x > 0 && ys[x - 1] >= 0 {
        ys[x - 1] as usize
    } else {
        cur_u
    };
    let next = if x + 1 < ys.len() && ys[x + 1] >= 0 {
        ys[x + 1] as usize
    } else {
        cur_u
    };
    // Meet neighbors halfway vertically so transitions render as crisp diagonals/steps
    let mid_prev = (prev + cur_u) / 2;
    let mid_next = (cur_u + next) / 2;
    let mut lo = cur_u.min(mid_prev).min(mid_next);
    let hi = cur_u.max(mid_prev).max(mid_next);
    if bold && hi == lo && cur_u > 0 {
        lo = cur_u - 1;
    }
    Some((lo.min(px_h - 1), hi.min(px_h - 1)))
}

/// Compact dual-channel Braille curve sparkline for real-time Network Download (blue) / Upload (teal).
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

        let mut peak = 8.0 * 1024.0;
        for &(d, u) in self.data {
            if d > peak {
                peak = d;
            }
            if u > peak {
                peak = u;
            }
        }

        let mut down_y = [-1i16; MAX_PX_W];
        let mut up_y = [-1i16; MAX_PX_W];
        resample_f64_curve(|i| self.data[i].0, n, px_w, px_h, peak, 128.0, &mut down_y);
        resample_f64_curve(|i| self.data[i].1, n, px_w, px_h, peak, 128.0, &mut up_y);

        for cy in 0..area.height as usize {
            for cx in 0..(px_w / 2) {
                let mut mask: u8 = 0;
                let mut down_dots = 0u8;
                let mut up_dots = 0u8;

                for dx in 0..2 {
                    let px = cx * 2 + dx;
                    let d_span = connected_stroke_span(&down_y[..px_w], px, px_h, false);
                    let u_span = connected_stroke_span(&up_y[..px_w], px, px_h, false);
                    let dy_top = down_y[px];

                    for dy in 0..4 {
                        let py_from_bottom = px_h - 1 - (cy * 4 + dy);
                        let is_d_line = d_span
                            .map(|(lo, hi)| py_from_bottom >= lo && py_from_bottom <= hi)
                            .unwrap_or(false);
                        let is_d_fill = dy_top > 1
                            && py_from_bottom < (dy_top as usize)
                            && ((px + py_from_bottom) % 2 == 0);
                        let is_u_line = u_span
                            .map(|(lo, hi)| py_from_bottom >= lo && py_from_bottom <= hi)
                            .unwrap_or(false);

                        if is_d_line || is_d_fill || is_u_line {
                            mask |= BRAILLE_DOTS[dx][dy];
                            if is_u_line {
                                up_dots += 2;
                            } else {
                                down_dots += 1;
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

/// High-resolution dual-series Unicode Braille continuous waveform chart (`2x4` sub-cell dot matrix):
/// renders Download as a crisp contour + light translucent dot shading underneath,
/// and Upload as a distinct bright continuous trace on top, with a 50% dotted reference line.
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

        let mut p_y = [-1i16; MAX_PX_W];
        let mut s_y = [-1i16; MAX_PX_W];
        resample_f64_curve(|i| self.data[i].0, n, px_w, px_h, peak, self.visible_floor, &mut p_y);
        resample_f64_curve(|i| self.data[i].1, n, px_w, px_h, peak, self.visible_floor, &mut s_y);

        let mid_row = area.height as usize / 2;
        for cy in 0..area.height as usize {
            for cx in 0..(px_w / 2) {
                let mut mask: u8 = 0;
                let mut p_weight = 0u8;
                let mut s_weight = 0u8;

                for dx in 0..2 {
                    let px = cx * 2 + dx;
                    let p_span = connected_stroke_span(&p_y[..px_w], px, px_h, true);
                    let s_span = connected_stroke_span(&s_y[..px_w], px, px_h, false);
                    let p_top = p_y[px];

                    for dy in 0..4 {
                        let py_from_bottom = px_h - 1 - (cy * 4 + dy);
                        let in_p_line = p_span
                            .map(|(lo, hi)| py_from_bottom >= lo && py_from_bottom <= hi)
                            .unwrap_or(false);
                        // Subtle translucent stipple beneath primary Download curve so curves stay readable
                        let in_p_fill = p_top > 1
                            && py_from_bottom < (p_top as usize)
                            && ((px + py_from_bottom) % 2 == 0)
                            && (py_from_bottom % 2 == 0);
                        let in_s_line = s_span
                            .map(|(lo, hi)| py_from_bottom >= lo && py_from_bottom <= hi)
                            .unwrap_or(false);

                        if in_p_line || in_p_fill || in_s_line {
                            mask |= BRAILLE_DOTS[dx][dy];
                            if in_s_line && !in_p_line {
                                s_weight += 3;
                            } else if in_s_line {
                                s_weight += 2;
                            } else if in_p_line {
                                p_weight += 2;
                            } else {
                                p_weight += 1;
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
                    let fg = if s_weight > p_weight {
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

/// Dual-hop network ping latency (`(gateway_ms, wan_ms)`) continuous Braille waveform chart:
/// - `> 0.0`: connected smooth line curve for Gateway (`gw_color`) and WAN (`wan_color`)
/// - `< 0.0`: timeout / packet drop highlighted with `×` and vertical dashed loss marker
/// - `== 0.0`: unprobed history slot (kept blank until probed)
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

        let mut peak_ms = 30.0f32;
        for &(gw, wan) in self.data {
            if gw > peak_ms {
                peak_ms = gw;
            }
            if wan > peak_ms {
                peak_ms = wan;
            }
        }

        let max_y = (px_h - 1) as f32;
        let mut gw_y = [-1i16; MAX_PX_W];
        let mut wan_y = [-1i16; MAX_PX_W];
        let mut loss_cols = [false; MAX_PX_W];

        for x in 0..px_w {
            let pos = if px_w <= 1 || n <= 1 {
                (n - 1) as f32
            } else {
                (x as f32 * (n - 1) as f32) / (px_w - 1) as f32
            };
            let i0 = (pos.floor() as usize).min(n - 1);
            let i1 = (i0 + 1).min(n - 1);
            let frac = pos - i0 as f32;
            let (g0, w0) = self.data[i0];
            let (g1, w1) = self.data[i1];

            if g0 < 0.0 || w0 < 0.0 || (frac > 0.5 && (g1 < 0.0 || w1 < 0.0)) {
                loss_cols[x] = true;
            }

            if g0 > 0.0 {
                let gv = if g1 > 0.0 { g0 + (g1 - g0) * frac } else { g0 };
                gw_y[x] = ((gv / peak_ms).clamp(0.0, 1.0) * max_y).round() as i16;
            } else if g1 > 0.0 && frac >= 0.5 {
                gw_y[x] = ((g1 / peak_ms).clamp(0.0, 1.0) * max_y).round() as i16;
            }

            if w0 > 0.0 {
                let wv = if w1 > 0.0 { w0 + (w1 - w0) * frac } else { w0 };
                wan_y[x] = ((wv / peak_ms).clamp(0.0, 1.0) * max_y).round() as i16;
            } else if w1 > 0.0 && frac >= 0.5 {
                wan_y[x] = ((w1 / peak_ms).clamp(0.0, 1.0) * max_y).round() as i16;
            }
        }

        let mid_row = area.height as usize / 2;
        for cy in 0..area.height as usize {
            for cx in 0..(px_w / 2) {
                let mut mask: u8 = 0;
                let mut gw_weight = 0u8;
                let mut wan_weight = 0u8;
                let mut has_loss = false;

                for dx in 0..2 {
                    let px = cx * 2 + dx;
                    if loss_cols[px] {
                        has_loss = true;
                        mask |= BRAILLE_DOTS[dx][0] | BRAILLE_DOTS[dx][2];
                        continue;
                    }
                    let g_span = connected_stroke_span(&gw_y[..px_w], px, px_h, false);
                    let w_span = connected_stroke_span(&wan_y[..px_w], px, px_h, true);
                    for dy in 0..4 {
                        let py_from_bottom = px_h - 1 - (cy * 4 + dy);
                        let in_g = g_span
                            .map(|(lo, hi)| py_from_bottom >= lo && py_from_bottom <= hi)
                            .unwrap_or(false);
                        let in_w = w_span
                            .map(|(lo, hi)| py_from_bottom >= lo && py_from_bottom <= hi)
                            .unwrap_or(false);
                        if in_g || in_w {
                            mask |= BRAILLE_DOTS[dx][dy];
                            if in_w {
                                wan_weight += 1;
                            }
                            if in_g {
                                gw_weight += 1;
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
                    } else if wan_weight >= gw_weight && wan_weight > 0 {
                        self.wan_color
                    } else {
                        self.gw_color
                    };
                    cell.set_char(ch).set_fg(fg).set_bg(self.bg);
                }
            }
        }
    }
}

/// Live Wi-Fi RF signal strength (`-90 dBm` .. `-30 dBm`) continuous Braille trace chart
/// with a subtle `-70 dBm` (Good/Fair threshold) dotted baseline so micro-fluctuations stay crisp.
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

        let max_y = (px_h - 1) as f32;
        let mut rssi_y = [-1i16; MAX_PX_W];
        let mut dbms = [0i16; MAX_PX_W];
        for x in 0..px_w {
            let pos = if px_w <= 1 || n <= 1 {
                (n - 1) as f32
            } else {
                (x as f32 * (n - 1) as f32) / (px_w - 1) as f32
            };
            let i0 = (pos.floor() as usize).min(n - 1);
            let i1 = (i0 + 1).min(n - 1);
            let frac = pos - i0 as f32;

            let raw = if any_history {
                let d0 = self.data[i0];
                let d1 = self.data[i1];
                if d0 < 0 && d1 < 0 {
                    (d0 as f32 + (d1 - d0) as f32 * frac).round() as i16
                } else if d0 < 0 {
                    d0
                } else if d1 < 0 && frac >= 0.5 {
                    d1
                } else {
                    0
                }
            } else if let Some(fb) = self.fallback_dbm {
                if x + 12 >= px_w {
                    fb.clamp(-100, -20) as i16
                } else {
                    0
                }
            } else {
                0
            };
            dbms[x] = raw;
            if raw < 0 {
                // Map -90 dBm (bottom) .. -30 dBm (top)
                let ratio = ((raw as f32 + 90.0) / 60.0).clamp(0.03, 1.0);
                rssi_y[x] = (ratio * max_y).round() as i16;
            }
        }

        // -70 dBm threshold reference guide row (`(-70 + 90) / 60 = 1/3` from bottom)
        let thresh_row = (area.height as usize).saturating_sub(1 + area.height as usize / 3);
        let mid_row = area.height as usize / 2;

        for cy in 0..area.height as usize {
            for cx in 0..(px_w / 2) {
                let mut mask: u8 = 0;
                let mut col_dbm: i16 = 0;
                for dx in 0..2 {
                    let px = cx * 2 + dx;
                    let span = connected_stroke_span(&rssi_y[..px_w], px, px_h, true);
                    if dbms[px] < 0 {
                        col_dbm = if col_dbm < 0 {
                            col_dbm.min(dbms[px])
                        } else {
                            dbms[px]
                        };
                    }
                    for dy in 0..4 {
                        let py_from_bottom = px_h - 1 - (cy * 4 + dy);
                        let on_line = span
                            .map(|(lo, hi)| py_from_bottom >= lo && py_from_bottom <= hi)
                            .unwrap_or(false);
                        // Very subtle baseline shading only right below (-70dBm threshold) so trace stays airy
                        if on_line {
                            mask |= BRAILLE_DOTS[dx][dy];
                        }
                    }
                }

                let cell = &mut buf[(area.x + cx as u16, area.y + cy as u16)];
                if mask == 0 {
                    if area.height >= 3 && (cy == thresh_row || cy == mid_row) && cx % 2 == 0 {
                        cell.set_char(if cy == thresh_row { '┄' } else { '·' })
                            .set_fg(self.gridline)
                            .set_bg(self.bg);
                    } else if area.height >= 2 && cy == mid_row && cx % 2 == 0 {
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

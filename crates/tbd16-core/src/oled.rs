//! Exact 128x64 monochrome SSD1309 OLED framebuffer renderer matching the dadamachines TBD-16 hardware.

use crate::font::{glyph_5x7, CHAR_ADVANCE};
use crate::synthdefs::ParamGraphic;

pub const OLED_W: usize = 128;
pub const OLED_H: usize = 64;

#[derive(Clone, PartialEq, Eq)]
pub struct OledFramebuffer {
    /// 128 * 64 monochrome pixel grid (true = lit white OLED pixel, false = deep black)
    pub pixels: [bool; OLED_W * OLED_H],
}

impl Default for OledFramebuffer {
    fn default() -> Self {
        Self {
            pixels: [false; OLED_W * OLED_H],
        }
    }
}

impl OledFramebuffer {
    /// Boot splash: the "ZS-16" wordmark at 3x scale over a small "for TBD" line.
    pub fn draw_boot_splash(&mut self) {
        self.clear();
        let title = "ZS-16";
        let scale = 3;
        let width = (title.len() * CHAR_ADVANCE - 1) as i32 * scale;
        self.draw_text_scaled((OLED_W as i32 - width) / 2, 14, title, scale);
        self.draw_text_centered(OLED_W as i32 / 2, 44, 21, "for TBD", true);
    }

    /// Draws `text` with every font pixel blown up to a `scale` x `scale` block.
    pub fn draw_text_scaled(&mut self, x: i32, y: i32, text: &str, scale: i32) {
        for (i, ch) in text.chars().enumerate() {
            let x0 = x + (i * CHAR_ADVANCE) as i32 * scale;
            for (col, bits) in glyph_5x7(ch).iter().enumerate() {
                for row in 0..7 {
                    if (bits >> row) & 1 != 0 {
                        self.fill_rect(
                            x0 + col as i32 * scale,
                            y + row * scale,
                            scale,
                            scale,
                            true,
                        );
                    }
                }
            }
        }
    }

    pub fn clear(&mut self) {
        self.pixels.fill(false);
    }

    #[inline]
    pub fn set(&mut self, x: i32, y: i32, on: bool) {
        if x >= 0 && y >= 0 && (x as usize) < OLED_W && (y as usize) < OLED_H {
            self.pixels[(y as usize) * OLED_W + (x as usize)] = on;
        }
    }

    #[inline]
    pub fn get(&self, x: usize, y: usize) -> bool {
        if x < OLED_W && y < OLED_H {
            self.pixels[y * OLED_W + x]
        } else {
            false
        }
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, on: bool) {
        for yy in y..(y + h) {
            for xx in x..(x + w) {
                self.set(xx, yy, on);
            }
        }
    }

    pub fn stroke_rect(&mut self, x: i32, y: i32, w: i32, h: i32, on: bool) {
        for xx in x..(x + w) {
            self.set(xx, y, on);
            self.set(xx, y + h - 1, on);
        }
        for yy in y..(y + h) {
            self.set(x, yy, on);
            self.set(x + w - 1, yy, on);
        }
    }

    pub fn draw_hline(&mut self, x0: i32, x1: i32, y: i32, on: bool) {
        let (a, b) = if x0 <= x1 { (x0, x1) } else { (x1, x0) };
        for x in a..=b {
            self.set(x, y, on);
        }
    }

    pub fn draw_dotted_vline(&mut self, x: i32, y0: i32, y1: i32) {
        let mut y = y0;
        while y <= y1 {
            self.set(x, y, true);
            y += 2;
        }
    }

    pub fn draw_line(&mut self, mut x0: i32, mut y0: i32, x1: i32, y1: i32, on: bool) {
        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        loop {
            self.set(x0, y0, on);
            if x0 == x1 && y0 == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x0 += sx;
            }
            if e2 <= dx {
                err += dx;
                y0 += sy;
            }
        }
    }

    pub fn draw_text(&mut self, x: i32, y: i32, text: &str, on: bool) {
        let mut cx = x;
        for ch in text.chars() {
            let cols = glyph_5x7(ch);
            for (c_idx, col_bits) in cols.iter().enumerate() {
                for row in 0..7 {
                    if (col_bits >> row) & 1 != 0 {
                        self.set(cx + c_idx as i32, y + row, on);
                    }
                }
            }
            cx += CHAR_ADVANCE as i32;
            if cx >= OLED_W as i32 {
                break;
            }
        }
    }

    pub fn draw_text_centered(&mut self, cx: i32, y: i32, max_chars: usize, text: &str, on: bool) {
        let clipped: String = text.chars().take(max_chars).collect();
        let n_chars = clipped.chars().count();
        let width = if n_chars == 0 {
            0
        } else {
            (n_chars * CHAR_ADVANCE - 1) as i32
        };
        self.draw_text(cx - width / 2, y, &clipped, on);
    }

    /// Compact proportional text clipped strictly to `max_px` width so labels NEVER touch dividers
    pub fn draw_text_compact_centered(
        &mut self,
        cx: i32,
        y: i32,
        max_px: usize,
        text: &str,
        on: bool,
    ) {
        if text.is_empty() {
            return;
        }
        let mut glyphs: Vec<([u8; 5], usize)> = Vec::new();
        let mut total_w = 0usize;
        for ch in text.chars() {
            let g = glyph_5x7(ch);
            let w = if ch == ' ' {
                2
            } else {
                let mut last = 0usize;
                for (i, &col) in g.iter().enumerate() {
                    if col != 0 {
                        last = i;
                    }
                }
                (last + 1).max(3)
            };
            let next_w = if glyphs.is_empty() {
                w
            } else {
                total_w + 1 + w
            };
            if next_w > max_px {
                break;
            }
            glyphs.push((g, w));
            total_w = next_w;
        }
        if glyphs.is_empty() {
            return;
        }
        let mut x = cx - (total_w as i32) / 2;
        for (cols, w) in glyphs {
            for (c_idx, col_bits) in cols.iter().take(w).enumerate() {
                for row in 0..7 {
                    if (col_bits >> row) & 1 != 0 {
                        self.set(x + c_idx as i32, y + row, on);
                    }
                }
            }
            x += (w + 1) as i32;
        }
    }

    /// Draws the dynamic pixel-art icon for one of the 4 bottom knob columns (cx, y=41..54)
    pub fn draw_param_graphic(&mut self, cx: i32, top_y: i32, kind: ParamGraphic, norm: f32) {
        let norm = norm.clamp(0.0, 1.0);
        let w = 22i32;
        let h = 11i32;
        let x0 = cx - w / 2;
        let mid_y = top_y + h / 2;

        match kind {
            ParamGraphic::SineWave => {
                // Frequency scales wave cycles from 0.7 to 2.2 cycles
                let cycles = 0.75 + norm * 1.45;
                let mut prev = None;
                for i in 0..=w {
                    let t = (i as f32 / w as f32) * std::f32::consts::TAU * cycles;
                    let py = mid_y + (t.sin() * (h as f32 * 0.45)).round() as i32;
                    let px = x0 + i;
                    if let Some((lx, ly)) = prev {
                        self.draw_line(lx, ly, px, py, true);
                    }
                    prev = Some((px, py));
                }
            }
            ParamGraphic::TriangleFilter => {
                // Triangle/bell peak shifts horizontally and height/width responds to value
                let half_w = 5 + (norm * 5.0).round() as i32;
                let peak_x = cx;
                let base_y = top_y + h;
                let peak_y = top_y + ((1.0 - norm) * 3.0).round() as i32;
                self.draw_line(peak_x - half_w, base_y, peak_x, peak_y, true);
                self.draw_line(peak_x, peak_y, peak_x + half_w, base_y, true);
                self.draw_hline(peak_x - half_w, peak_x + half_w, base_y, true);
            }
            ParamGraphic::DecayCurve => {
                // Exponential decay envelope whose slope stretches with value
                let rate = 4.5 - norm * 3.6;
                let mut prev = None;
                for i in 0..=w {
                    let u = i as f32 / w as f32;
                    let env = (-u * rate).exp();
                    let px = x0 + i;
                    let py = top_y + h - (env * h as f32).round() as i32;
                    if let Some((lx, ly)) = prev {
                        self.draw_line(lx, ly, px, py, true);
                    }
                    prev = Some((px, py));
                }
            }
            ParamGraphic::DirtWave => {
                // Wavefold / drive shape: smooth circle/sine morphs into jagged grit
                let mut prev = None;
                for i in 0..=w {
                    let u = i as f32 / w as f32;
                    let base = (u * std::f32::consts::TAU * 1.25).sin();
                    let grit = (u * std::f32::consts::TAU * 5.0).sin() * norm * 0.65;
                    let shaped = (base * (1.0 + norm * 2.2) + grit).clamp(-1.0, 1.0);
                    let px = x0 + i;
                    let py = mid_y - (shaped * (h as f32 * 0.45)).round() as i32;
                    if let Some((lx, ly)) = prev {
                        self.draw_line(lx, ly, px, py, true);
                    }
                    prev = Some((px, py));
                }
            }
            ParamGraphic::LevelBar => {
                let bw = 18;
                let bx = cx - bw / 2;
                self.stroke_rect(bx, top_y + 2, bw, 7, true);
                let fill = ((bw - 2) as f32 * norm).round() as i32;
                if fill > 0 {
                    self.fill_rect(bx + 1, top_y + 3, fill, 5, true);
                }
            }
            ParamGraphic::PanDial => {
                let bw = 20;
                let bx = cx - bw / 2;
                self.draw_hline(bx, bx + bw, mid_y, true);
                self.draw_line(cx, mid_y - 3, cx, mid_y + 3, true);
                let marker_x = bx + (norm * bw as f32).round() as i32;
                self.fill_rect(marker_x - 1, mid_y - 3, 3, 7, true);
            }
            ParamGraphic::RingDial => {
                // Pixel-art circular ring with value indicator hand
                let r = 5.0f32;
                for deg in (0..360).step_by(18) {
                    let rad = (deg as f32).to_radians();
                    let px = cx + (rad.cos() * r).round() as i32;
                    let py = mid_y + (rad.sin() * r).round() as i32;
                    self.set(px, py, true);
                }
                let angle = (-225.0 + norm * 270.0).to_radians();
                let ix = cx + (angle.cos() * (r - 1.0)).round() as i32;
                let iy = mid_y + (angle.sin() * (r - 1.0)).round() as i32;
                self.draw_line(cx, mid_y, ix, iy, true);
            }
        }
    }
}

/// Column specification for the 4-knob OLED parameter footer
#[derive(Debug, Clone)]
pub struct OledParamColumn {
    pub label: String,
    pub value_text: String,
    pub norm: f32,
    pub graphic: ParamGraphic,
    pub locked: bool,
}

impl OledFramebuffer {
    /// Renders the 4-column knob footer matching official TBD-16 OLED layout (`sound_page0.png`)
    pub fn draw_four_param_columns(
        &mut self,
        cols: &[OledParamColumn; 4],
        page_idx: usize,
        page_count: usize,
        selected_col: Option<usize>,
    ) {
        // Left vertical page indicator dots (x = 1..3)
        let dots = page_count.clamp(1, 5);
        for d in 0..dots {
            let dy = 39 + (d as i32) * 5;
            if d == page_idx {
                self.fill_rect(1, dy, 3, 3, true);
            } else {
                self.set(2, dy + 1, true);
            }
        }

        // 4 column centers: 21, 51, 81, 111; dotted dividers at 36, 66, 96
        let centers = [21i32, 51, 81, 111];
        for &div_x in &[36i32, 66, 96] {
            self.draw_dotted_vline(div_x, 34, 62);
        }

        for (i, col) in cols.iter().enumerate() {
            let cx = centers[i];
            if selected_col == Some(i) {
                self.draw_hline(cx - 4, cx + 4, 32, true);
            }
            if !col.label.is_empty() {
                self.draw_text_compact_centered(cx, 35, 25, &col.label, true);
                self.draw_param_graphic(cx, 44, col.graphic, col.norm);
                let val_str = if col.locked {
                    format!("<{}", col.value_text)
                } else {
                    col.value_text.clone()
                };
                self.draw_text_compact_centered(cx, 57, 25, &val_str, true);
            }
        }
    }

    /// Renders the standard TBD-16 top 3 header rows (track/title, BPM, Play/Stop + 16-track bar, mode/len/pattern, page + 16-step dots)
    #[expect(
        clippy::too_many_arguments,
        reason = "public renderer API shared with the UI crate"
    )]
    pub fn draw_groovebox_header(
        &mut self,
        track_num_1based: usize,
        machine_short: &str,
        bpm: f32,
        playing: bool,
        recording: bool,
        screen_label: &str,
        mode_label: &str,
        pattern_len: usize,
        pattern_1based: usize,
        page_label: &str,
        track_flashes: &[f32],
        active_track: usize,
        step_actives: &[bool],
        playhead_step: Option<usize>,
    ) {
        // Row 0 (y=0): "01 SynKik 120 Ply |..............."
        let title = format!("{:02} {}", track_num_1based, machine_short);
        let clipped_title: String = title.chars().take(8).collect();
        self.draw_text(0, 0, &clipped_title, true);

        let bpm_txt = format!("{:3}", bpm.round() as i32);
        self.draw_text(53, 0, &bpm_txt, true);

        self.draw_text(75, 0, if playing { "Ply" } else { "Stp" }, true);

        // 16-track mini activity bar on top right (x=96..128, 2px per track)
        for ti in 0..16 {
            let tx = 96 + (ti as i32) * 2;
            let flash = track_flashes.get(ti).copied().unwrap_or(0.0);
            if ti == active_track {
                self.fill_rect(tx, 0, 2, 7, true);
                self.set(tx, 5, false); // notch for active track like sound_page0.png
            } else if flash > 0.15 {
                let h = (flash * 6.0).ceil() as i32;
                self.fill_rect(tx, 7 - h, 1, h, true);
            } else {
                self.set(tx, 6, true);
            }
        }

        // Row 1 (y=10): "SOUND  NORM  L16 P1 ."
        self.draw_text(0, 10, screen_label, true);
        let short_mode: String = mode_label.chars().take(4).collect();
        self.draw_text(40, 10, &short_mode, true);
        let len_pat = format!("L{:02} P{}", pattern_len.min(64), pattern_1based);
        self.draw_text(74, 10, &len_pat, true);
        if recording {
            self.fill_rect(122, 12, 3, 3, true);
        } else {
            self.set(123, 13, true);
        }

        // Row 2 (y=20): "Page 1" + 16-step dot bar on right (x=62..126, 4px pitch)
        self.draw_text(0, 20, page_label, true);
        for s in 0..16 {
            let sx = 62 + (s as i32) * 4;
            let is_playhead = playhead_step == Some(s);
            let is_active = step_actives.get(s).copied().unwrap_or(false);
            if is_playhead {
                self.fill_rect(sx, 20, 3, 6, true);
                if is_active {
                    self.set(sx + 1, 22, false);
                }
            } else if is_active {
                self.fill_rect(sx, 22, 2, 4, true);
            } else {
                self.set(sx + 1, 24, true);
            }
        }
    }
}

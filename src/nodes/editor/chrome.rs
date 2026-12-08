//! THE SCRIBE // NODE 04: PROCEDURAL WINDOW CHROME & ANALOG CRT SHUTDOWN ENGINE
//! Centennial Standard 2098 | ENMEICORP Doneware Invariance
//!
//! Pure-CPU procedural window controls:
//! - Strictly 2 controls: Minimize (`—`) and Close (`✕`). No useless maximize clutter.
//! - Infallible SWAR bounds-checked hover states and active depressions.
//! - Fitts's Law Top-Right corner snapping for Close.
//! - Cinematic 660ms CRT Shutdown Collapse Sequence.

use std::time::Instant;
use super::raster::{draw_hairline_h, draw_rect_border, fill_rect, set_pixel};

pub const CHROME_BTN_W: usize = 34;
pub const CHROME_BTN_H: usize = 26;
pub const CHROME_TOP_INSET: usize = 8;
pub const CHROME_RIGHT_INSET: usize = 12;
pub const CHROME_GAP: usize = 4;
pub const CRT_SHUTDOWN_DURATION_SECS: f32 = 0.66;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChromeButton {
    Minimize,
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChromeAction {
    None,
    Minimize,
    CloseRequested,
}

#[derive(Debug, Clone, Copy)]
pub struct ChromePalette {
    pub btn_bg: u32,
    pub btn_border: u32,
    pub btn_hover: u32,
    pub btn_pressed: u32,
    pub glyph_idle: u32,
    pub glyph_hover: u32,
    pub close_hover_bg: u32,
    pub close_hover_glyph: u32,
}

impl ChromePalette {
    pub const fn light() -> Self {
        Self {
            btn_bg: 0x00EAE5DB,
            btn_border: 0x00C4BDAF,
            btn_hover: 0x00DFD9CD,
            btn_pressed: 0x00D0C9B8,
            glyph_idle: 0x00686358,
            glyph_hover: 0x00C5A059,
            close_hover_bg: 0x00A3382C,
            close_hover_glyph: 0x00F3EFE6,
        }
    }

    pub const fn dark() -> Self {
        Self {
            btn_bg: 0x00222429,
            btn_border: 0x003C404A,
            btn_hover: 0x002C2F36,
            btn_pressed: 0x001A1C20,
            glyph_idle: 0x00838079,
            glyph_hover: 0x00D4A853,
            close_hover_bg: 0x008E2B20,
            close_hover_glyph: 0x00EDEDED,
        }
    }
}

pub struct WindowChrome {
    pub hovered: Option<ChromeButton>,
    pub pressed: Option<ChromeButton>,
    pub is_maximized: bool,
}

impl WindowChrome {
    pub fn new() -> Self {
        Self {
            hovered: None,
            pressed: None,
            is_maximized: true,
        }
    }

    pub fn button_rect(&self, button: ChromeButton, fb_w: usize) -> (isize, isize, usize, usize) {
        let total_w = 2 * CHROME_BTN_W + CHROME_GAP;
        if fb_w < total_w + CHROME_RIGHT_INSET {
            return (0, 0, 0, 0);
        }

        let right_anchor = (fb_w - CHROME_RIGHT_INSET) as isize;
        let y = CHROME_TOP_INSET as isize;

        let x = match button {
            ChromeButton::Close => right_anchor - (CHROME_BTN_W as isize),
            ChromeButton::Minimize => right_anchor - (2 * CHROME_BTN_W + CHROME_GAP) as isize,
        };

        (x, y, CHROME_BTN_W, CHROME_BTN_H)
    }

    pub fn hit_test(&self, mx: isize, my: isize, fb_w: usize, fb_h: usize) -> Option<ChromeButton> {
        if fb_w < 100 || fb_h < 40 {
            return None;
        }

        let (cx, cy, _, ch) = self.button_rect(ChromeButton::Close, fb_w);
        if mx >= cx && mx < fb_w as isize && my >= 0 && my <= (cy + ch as isize + 2) {
            return Some(ChromeButton::Close);
        }

        let buttons = [ChromeButton::Close, ChromeButton::Minimize];
        for &btn in &buttons {
            let (bx, by, bw, bh) = self.button_rect(btn, fb_w);
            if mx >= bx && mx < bx + (bw as isize) && my >= by && my < by + (bh as isize) {
                return Some(btn);
            }
        }

        None
    }

    pub fn handle_mouse_move(&mut self, mx: isize, my: isize, fb_w: usize, fb_h: usize) -> bool {
        let new_hover = self.hit_test(mx, my, fb_w, fb_h);
        if new_hover != self.hovered {
            self.hovered = new_hover;
            true
        } else {
            false
        }
    }

    pub fn handle_mouse_down(&mut self, mx: isize, my: isize, fb_w: usize, fb_h: usize) -> bool {
        let hit = self.hit_test(mx, my, fb_w, fb_h);
        self.pressed = hit;
        hit.is_some()
    }

    pub fn handle_mouse_up(&mut self, mx: isize, my: isize, fb_w: usize, fb_h: usize) -> ChromeAction {
        let hit = self.hit_test(mx, my, fb_w, fb_h);
        let pressed = self.pressed.take();

        match (pressed, hit) {
            (Some(ChromeButton::Minimize), Some(ChromeButton::Minimize)) => ChromeAction::Minimize,
            (Some(ChromeButton::Close), Some(ChromeButton::Close)) => ChromeAction::CloseRequested,
            _ => ChromeAction::None,
        }
    }

    pub fn render(
        &self,
        fb: &mut [u32],
        fb_w: usize,
        fb_h: usize,
        pal: &ChromePalette,
        mx: isize,
        my: isize,
    ) {
        if fb_w < 100 || fb_h < 40 { return; }

        let hovered_btn = self.hit_test(mx, my, fb_w, fb_h);
        let buttons = [ChromeButton::Minimize, ChromeButton::Close];

        for &btn in &buttons {
            let (bx, by, bw, bh) = self.button_rect(btn, fb_w);
            let is_hover = hovered_btn == Some(btn);
            let is_pressed = self.pressed == Some(btn) && is_hover;

            let (bg_col, border_col, glyph_col) = if btn == ChromeButton::Close && is_hover {
                (pal.close_hover_bg, pal.close_hover_bg, pal.close_hover_glyph)
            } else if is_pressed {
                (pal.btn_pressed, pal.glyph_hover, pal.glyph_hover)
            } else if is_hover {
                (pal.btn_hover, pal.glyph_hover, pal.glyph_hover)
            } else {
                (pal.btn_bg, pal.btn_border, pal.glyph_idle)
            };

            fill_rect(fb, fb_w, fb_h, bx + 1, by + 1, bw.saturating_sub(2), bh.saturating_sub(2), bg_col);
            draw_rect_border(fb, fb_w, fb_h, bx, by, bw, bh, border_col);

            let cx = bx + (bw as isize) / 2;
            let cy = by + (bh as isize) / 2 + if is_pressed { 1 } else { 0 };

            match btn {
                ChromeButton::Minimize => {
                    draw_hairline_h(fb, fb_w, fb_h, cx - 5, cx + 6, cy + 3, glyph_col);
                    draw_hairline_h(fb, fb_w, fb_h, cx - 5, cx + 6, cy + 4, glyph_col);
                }
                ChromeButton::Close => {
                    for i in -4..=4 {
                        set_pixel(fb, fb_w, fb_h, cx + i, cy + i, glyph_col);
                        set_pixel(fb, fb_w, fb_h, cx + i, cy - i, glyph_col);
                    }
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShutdownPhase {
    Inactive,
    FadingOut { start_time: Instant, duration_secs: f32 },
    Terminated,
}

pub struct EnmeiShutdown {
    pub phase: ShutdownPhase,
    pub duration_secs: f32,
}

impl EnmeiShutdown {
    pub fn new(duration_secs: f32) -> Self {
        Self {
            phase: ShutdownPhase::Inactive,
            duration_secs: duration_secs.max(0.66),
        }
    }

    pub fn trigger(&mut self) {
        if let ShutdownPhase::Inactive = self.phase {
            self.phase = ShutdownPhase::FadingOut {
                start_time: Instant::now(),
                duration_secs: CRT_SHUTDOWN_DURATION_SECS,
            };
        }
    }

    #[inline(always)]
    pub fn is_active(&self) -> bool { matches!(self.phase, ShutdownPhase::FadingOut { .. }) }
    #[inline(always)]
    pub fn is_terminated(&self) -> bool { matches!(self.phase, ShutdownPhase::Terminated) }

    pub fn linear_progress(&self) -> f32 {
        match self.phase {
            ShutdownPhase::Inactive => 0.0,
            ShutdownPhase::FadingOut { start_time, duration_secs } => {
                let elapsed = start_time.elapsed().as_secs_f32();
                (elapsed / duration_secs).clamp(0.0, 1.0)
            }
            ShutdownPhase::Terminated => 1.0,
        }
    }

    #[inline(always)]
    pub fn plateau_alpha(&self) -> f32 {
        let t = self.linear_progress();
        (1.0 - (t / 0.12).clamp(0.0, 1.0)).max(0.0)
    }

    #[inline(always)]
    pub fn audio_attenuation(&self) -> f32 {
        let t = self.linear_progress();
        if t >= 1.0 { 0.0 } else { (1.0 - t) * 10.0f32.powf(-2.5 * t) }
    }

    pub fn update_and_render(
        &mut self,
        buffer: &mut [u32],
        width: usize,
        height: usize,
        enmei_asset: Option<(&[u32], usize, usize)>,
    ) -> bool {
        match self.phase {
            ShutdownPhase::Inactive => false,
            ShutdownPhase::FadingOut { start_time, duration_secs } => {
                let elapsed = start_time.elapsed().as_secs_f32();

                if elapsed >= duration_secs {
                    buffer.fill(0x00000000);
                    self.phase = ShutdownPhase::Terminated;
                    return true;
                }

                let center_y = height / 2;
                let center_x = width / 2;

                if elapsed < 0.08 {
                    let progress = elapsed / 0.08;
                    let half_h = (((height as f32) * 0.5 * (1.0 - progress * 0.85)) as usize).max(4);
                    let y_start = center_y.saturating_sub(half_h);
                    let y_end = (center_y + half_h).min(height);

                    for y in 0..y_start {
                        let off = y * width;
                        buffer[off..(off + width)].fill(0x00000000);
                    }
                    for y in y_end..height {
                        let off = y * width;
                        buffer[off..(off + width)].fill(0x00000000);
                    }

                    let boost = 1.0 + progress * 0.4;
                    for y in y_start..y_end {
                        let row_offset = y * width;
                        for x in 0..width {
                            let p = buffer[row_offset + x];
                            let r = (((p >> 16) & 0xFF) as f32 * boost).min(255.0) as u32;
                            let g = (((p >> 8) & 0xFF) as f32 * boost).min(255.0) as u32;
                            let b = ((p & 0xFF) as f32 * boost).min(255.0) as u32;
                            buffer[row_offset + x] = (r << 16) | (g << 8) | b;
                        }
                    }
                } else if elapsed < 0.46 {
                    buffer.fill(0x00000000);
                    if let Some((img_pixels, img_w, img_h)) = enmei_asset {
                        if img_w > 0 && img_h > 0 && img_pixels.len() >= img_w * img_h {
                            let t = (elapsed - 0.08) / 0.38;
                            let intensity = (t * std::f32::consts::PI).sin().powf(0.8);
                            let dst_x0 = (width.saturating_sub(img_w)) / 2;
                            let dst_y0 = (height.saturating_sub(img_h)) / 2;

                            for py in 0..img_h {
                                let dy = dst_y0 + py;
                                if dy >= height { break; }
                                let row_offset = dy * width;
                                let scanline_dim = if (dy % 2) == 0 { 0.92 } else { 1.0 };
                                let final_mult = intensity * scanline_dim;

                                for px in 0..img_w {
                                    let dx = dst_x0 + px;
                                    if dx >= width { break; }
                                    let p = img_pixels[py * img_w + px];
                                    let a = (p >> 24) & 0xFF;
                                    let r = (p >> 16) & 0xFF;
                                    let g = (p >> 8) & 0xFF;
                                    let b = p & 0xFF;

                                    if a > 10 && (r | g | b) > 10 {
                                        let nr = (r as f32 * final_mult).min(255.0) as u32;
                                        let ng = (g as f32 * final_mult).min(255.0) as u32;
                                        let nb = (b as f32 * final_mult).min(255.0) as u32;
                                        buffer[row_offset + dx] = (nr << 16) | (ng << 8) | nb;
                                    }
                                }
                            }
                        }
                    }
                } else if elapsed < 0.62 {
                    buffer.fill(0x00000000);
                    let progress = (elapsed - 0.46) / 0.16;
                    let half_w = (((width as f32) * 0.5 * (1.0 - progress.powf(1.4))) as usize).max(1);
                    let x_start = center_x.saturating_sub(half_w);
                    let x_end = (center_x + half_w).min(width);

                    for dy in 0..2 {
                        let target_y = center_y as isize - 1 + dy as isize;
                        if target_y >= 0 && (target_y as usize) < height {
                            let row_offset = (target_y as usize) * width;
                            for x in x_start..x_end {
                                let dist = (x as f32 - center_x as f32).abs() / (half_w as f32);
                                let edge_fade = (1.0 - dist.powi(2)).max(0.0);
                                let r = (245.0 * edge_fade) as u32;
                                let g = (255.0 * edge_fade) as u32;
                                let b = (255.0 * edge_fade) as u32;
                                buffer[row_offset + x] = (r << 16) | (g << 8) | b;
                            }
                        }
                    }
                } else {
                    buffer.fill(0x00000000);
                    let decay_t = (elapsed - 0.62) / 0.04;
                    let energy = (-decay_t).exp().max(0.0);

                    for dy in -1..=1 {
                        let y_isize = center_y as isize + dy;
                        if y_isize < 0 || (y_isize as usize) >= height { continue; }
                        let y = y_isize as usize;
                        let row_offset = y * width;
                        for dx in -1..=1 {
                            let x_isize = center_x as isize + dx;
                            if x_isize < 0 || (x_isize as usize) >= width { continue; }
                            let x = x_isize as usize;
                            let dist_sq = (dx * dx + dy * dy) as f32;
                            let falloff = (1.5 - dist_sq * 0.5).max(0.0) * energy;
                            let r = (255.0 * falloff) as u32;
                            let g = (250.0 * falloff) as u32;
                            let b = (230.0 * falloff) as u32;
                            buffer[row_offset + x] = (r << 16) | (g << 8) | b;
                        }
                    }
                }

                false
            }
            ShutdownPhase::Terminated => true,
        }
    }

    pub fn reset(&mut self) {
        self.phase = ShutdownPhase::Inactive;
    }
}
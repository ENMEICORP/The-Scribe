//! THE SCRIBE // NODE 02: SPLASH SCREEN & AUDIO SEQUENCE
//! Centennial Standard 2098 | ENMEICORP Doneware Invariance
//!
//! Synchronized 10.0-second prologue:
//! - Window: 950 x 540 centered on workspace.
//! - Canvas Base: Egyptian Sandstone (#e9dfc7 / 0x00E9DFC7).
//! - Sequential emergence over EnmeiCS.ogg soundtrack.
//! - BgTS.png mosaic opacity rises from start.
//! - VisualTS.png (400x304) Hermite exposure reveal at y=55.
//! - titleTS.png (400x64) harmonic wave reveal at y=375.
//! - enmeilogo.png (96x16, shared from EditorAssets) settles at 60% opacity at y=485.
//! - Master fade dissolves gracefully into bare #e9dfc7 canvas.

#[cfg(windows)]
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink};
#[cfg(windows)]
use std::io::Cursor;

pub const FRAME_WIDTH: usize = 950;
pub const FRAME_HEIGHT: usize = 540;

// Base Canvas Color: #e9dfc7 (Warm Egyptian Sandstone)
pub const CANVAS_COLOR: u32 = 0x00E9DFC7;

// Timing constants (in seconds)
pub const SPLASH_TOTAL_DURATION: f64 = 10.00;
pub const MASTER_FADE_START: f64 = 8.80;

// =========================================================================
// ASSET STORAGE (Embedded PNGs — enmeilogo.png shared from EditorAssets)
// =========================================================================

pub struct SplashAssets {
    pub bg_pixels: Vec<u32>,
    pub bg_w: usize,
    pub bg_h: usize,

    pub art_pixels: Vec<u32>,
    pub art_lum: Vec<u8>,
    pub art_w: usize,
    pub art_h: usize,

    pub title_pixels: Vec<u32>,
    pub title_w: usize,
    pub title_h: usize,
}

#[inline]
fn decode_argb(bytes: &[u8], err: &str) -> (Vec<u32>, usize, usize) {
    let img = image::load_from_memory(bytes).expect(err).to_rgba8();
    let (w, h) = (img.width() as usize, img.height() as usize);
    let pixels = img
        .pixels()
        .map(|p| {
            ((p[3] as u32) << 24) | ((p[0] as u32) << 16) | ((p[1] as u32) << 8) | (p[2] as u32)
        })
        .collect();
    (pixels, w, h)
}

impl SplashAssets {
    /// Loads and pre-decodes splash-only assets into 0xAARRGGBB linear buffers.
    pub fn load() -> Self {
        const BG_BYTES: &[u8] =
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/BgTS.png"));
        let (bg_pixels, bg_w, bg_h) = decode_argb(BG_BYTES, "Missing assets/BgTS.png");

        const ART_BYTES: &[u8] =
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/VisualTS.png"));
        let (art_pixels, art_w, art_h) = decode_argb(ART_BYTES, "Missing assets/VisualTS.png");

        let art_lum: Vec<u8> = art_pixels
            .iter()
            .map(|&px| {
                let r = (px >> 16) & 0xFF;
                let g = (px >> 8) & 0xFF;
                let b = px & 0xFF;
                ((77 * r + 150 * g + 29 * b) >> 8) as u8
            })
            .collect();

        const TITLE_BYTES: &[u8] =
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/titleTS.png"));
        let (title_pixels, title_w, title_h) =
            decode_argb(TITLE_BYTES, "Missing assets/titleTS.png");

        Self {
            bg_pixels,
            bg_w,
            bg_h,
            art_pixels,
            art_lum,
            art_w,
            art_h,
            title_pixels,
            title_w,
            title_h,
        }
    }
}

// =========================================================================
// AUDIO SUBSYSTEM
// =========================================================================

#[cfg(windows)]
pub struct SplashAudio {
    _stream: OutputStream,
    _stream_handle: OutputStreamHandle,
    pub sink: Sink,
}

#[cfg(windows)]
impl SplashAudio {
    pub fn try_new() -> Option<Self> {
        let (stream, stream_handle) = OutputStream::try_default().ok()?;
        let sink = Sink::try_new(&stream_handle).ok()?;

        const SOUND_BYTES: &[u8] = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/Sound/EnmeiCS.ogg"
        ));
        let cursor = Cursor::new(SOUND_BYTES);

        if let Ok(source) = Decoder::new(cursor) {
            sink.append(source);
            sink.play();
        }

        Some(Self {
            _stream: stream,
            _stream_handle: stream_handle,
            sink,
        })
    }
}

#[cfg(not(windows))]
pub struct DummySink;

#[cfg(not(windows))]
impl DummySink {
    #[inline(always)]
    pub fn set_volume(&self, _volume: f32) {}
    #[inline(always)]
    pub fn stop(&self) {}
}

#[cfg(not(windows))]
pub struct SplashAudio {
    pub sink: DummySink,
}

#[cfg(not(windows))]
impl SplashAudio {
    pub fn try_new() -> Option<Self> {
        None
    }
}

// =========================================================================
// SPLASH STATE MACHINE & SWAR RENDERER
// =========================================================================

pub struct SplashState {
    pub elapsed_time: f64,
    pub is_finished: bool,
    pub audio: Option<SplashAudio>,
}

impl Default for SplashState {
    fn default() -> Self {
        Self::new()
    }
}

impl SplashState {
    pub fn new() -> Self {
        let audio = SplashAudio::try_new();
        Self {
            elapsed_time: 0.0,
            is_finished: false,
            audio,
        }
    }

    #[inline]
    pub fn finish(&mut self) {
        if let Some(audio) = self.audio.take() {
            audio.sink.stop();
        }
        self.is_finished = true;
    }

    pub fn update(&mut self, dt: f64) {
        if self.is_finished {
            return;
        }
        self.elapsed_time += dt;

        // Smooth software volume decay from 8.80s to 10.00s
        if let Some(audio) = &self.audio {
            if self.elapsed_time > MASTER_FADE_START {
                let volume = ((SPLASH_TOTAL_DURATION - self.elapsed_time)
                    / (SPLASH_TOTAL_DURATION - MASTER_FADE_START))
                    .clamp(0.0, 1.0) as f32;
                audio.sink.set_volume(volume);
            }
        }

        if self.elapsed_time >= SPLASH_TOTAL_DURATION {
            self.finish();
        }
    }

    /// Renders the frame into a 950x540 linear RGB framebuffer (0x00RRGGBB).
    /// `logo` accepts the shared `(pixels, width, height)` buffer from `EditorAssets`.
    pub fn render(
        &self,
        fb: &mut [u32],
        fb_w: usize,
        fb_h: usize,
        assets: &SplashAssets,
        logo: (&[u32], usize, usize),
    ) {
        let t = self.elapsed_time;

        // Master visual fade factor (1.0 down to 0.0 between 8.80s and 10.00s)
        let master_fade = if t > MASTER_FADE_START {
            ((SPLASH_TOTAL_DURATION - t) / (SPLASH_TOTAL_DURATION - MASTER_FADE_START))
                .clamp(0.0, 1.0)
        } else {
            1.0
        };

        // 1. Base Sandstone Canvas (#e9dfc7)
        fb.fill(CANVAS_COLOR);

        if master_fade <= 0.0 || fb_w == 0 || fb_h == 0 {
            return;
        }
        let master_q8 = (master_fade * 256.0).round() as u32;

        // 2. Terracotta Mosaic (BgTS.png, 950x540)
        const MOSAIC_PLATEAU: f64 = 7.50;
        let raw_t = (t / MOSAIC_PLATEAU).clamp(0.0, 1.0);
        let bg_progress = (raw_t * raw_t) * master_fade;
        let bg_q8 = (bg_progress * 256.0).round() as u32;

        if bg_q8 > 0 && assets.bg_w > 0 && assets.bg_h > 0 {
            if fb_w == assets.bg_w && fb_h == assets.bg_h {
                let len = fb.len().min(assets.bg_pixels.len());
                for (dst, &px) in fb[..len].iter_mut().zip(&assets.bg_pixels[..len]) {
                    let na = (px >> 24) & 0xFF;
                    if na > 0 {
                        let na_q8 = na + (na >> 7);
                        let eff_q8 = (na_q8 * bg_q8) >> 8;
                        if eff_q8 > 0 {
                            *dst = blend_swar_q8(*dst, px, eff_q8);
                        }
                    }
                }
            } else {
                let step_x = ((assets.bg_w << 16) / fb_w) as u32;
                let step_y = ((assets.bg_h << 16) / fb_h) as u32;
                let max_sx = assets.bg_w - 1;
                let max_sy = assets.bg_h - 1;
                let mut fp_y = 0u32;

                for y in 0..fb_h {
                    let sy = ((fp_y >> 16) as usize).min(max_sy);
                    let dst_row = y * fb_w;
                    let src_row = sy * assets.bg_w;
                    let mut fp_x = 0u32;

                    for x in 0..fb_w {
                        let sx = ((fp_x >> 16) as usize).min(max_sx);
                        let px = assets.bg_pixels[src_row + sx];
                        let na = (px >> 24) & 0xFF;
                        if na > 0 {
                            let na_q8 = na + (na >> 7);
                            let eff_q8 = (na_q8 * bg_q8) >> 8;
                            if eff_q8 > 0 {
                                fb[dst_row + x] = blend_swar_q8(fb[dst_row + x], px, eff_q8);
                            }
                        }
                        fp_x = fp_x.wrapping_add(step_x);
                    }
                    fp_y = fp_y.wrapping_add(step_y);
                }
            }
        }

        // 3. Central Scribe artwork (VisualTS.png, 400x304)
        let art_dest_x = (fb_w.saturating_sub(assets.art_w)) / 2;
        let art_dest_y = 55;

        if t >= 0.50 {
            let raw_p = ((t - 0.50) / 2.70).clamp(0.0, 1.0);
            let exposure = raw_p * raw_p * (3.0 - 2.0 * raw_p);
            let art_alpha_q8 = (exposure * master_fade * 256.0).round() as u32;

            if art_alpha_q8 > 0 {
                let mut gain_lut = [0u32; 256];
                for (i, slot) in gain_lut.iter_mut().enumerate() {
                    let lum = i as f64 / 255.0;
                    let factor = (exposure * (1.2 + 0.5 * lum)).clamp(0.0, 1.0);
                    *slot = (factor * 256.0).round() as u32;
                }

                let dy_end = assets.art_h.min(fb_h.saturating_sub(art_dest_y));
                let dx_end = assets.art_w.min(fb_w.saturating_sub(art_dest_x));

                for dy in 0..dy_end {
                    let dst_row = (art_dest_y + dy) * fb_w + art_dest_x;
                    let src_row = dy * assets.art_w;

                    for dx in 0..dx_end {
                        let px = assets.art_pixels[src_row + dx];
                        let na = (px >> 24) & 0xFF;
                        if na > 0 {
                            let pf_q8 = gain_lut[assets.art_lum[src_row + dx] as usize];
                            let rb_exp = (((px & 0x00FF_00FF) * pf_q8) >> 8) & 0x00FF_00FF;
                            let g_exp = (((px & 0x0000_FF00) * pf_q8) >> 8) & 0x0000_FF00;
                            let exposed_px = rb_exp | g_exp;

                            let na_q8 = na + (na >> 7);
                            let eff_q8 = (na_q8 * art_alpha_q8) >> 8;
                            if eff_q8 > 0 {
                                fb[dst_row + dx] =
                                    blend_swar_q8(fb[dst_row + dx], exposed_px, eff_q8);
                            }
                        }
                    }
                }
            }
        }

        // 4. Title typography (titleTS.png, 400x64) harmonic wave reveal
        let title_dest_x = (fb_w.saturating_sub(assets.title_w)) / 2;
        let title_dest_y = 375;

        if t >= 2.20 {
            let wave_progress = ((t - 2.20) / 3.40).clamp(0.0, 1.0);
            let wave_front_base = wave_progress * (assets.title_w as f64 + 40.0) - 20.0;
            let dy_end = assets.title_h.min(fb_h.saturating_sub(title_dest_y));
            let dx_clip = assets.title_w.min(fb_w.saturating_sub(title_dest_x));

            for dy in 0..dy_end {
                let wave_offset = 3.0 * ((dy as f64 * 0.12) + (t * 3.5)).sin();
                let threshold = wave_front_base + wave_offset;
                if threshold < 0.0 {
                    continue;
                }
                let reveal_end = ((threshold.floor() as usize) + 1).min(dx_clip);
                let dst_row = (title_dest_y + dy) * fb_w + title_dest_x;
                let src_row = dy * assets.title_w;

                for dx in 0..reveal_end {
                    let px = assets.title_pixels[src_row + dx];
                    let na = (px >> 24) & 0xFF;
                    if na > 12 {
                        let na_q8 = na + (na >> 7);
                        let eff_q8 = (na_q8 * master_q8) >> 8;
                        if eff_q8 > 0 {
                            fb[dst_row + dx] = blend_swar_q8(fb[dst_row + dx], px, eff_q8);
                        }
                    }
                }
            }
        }

        // 5. Bottom logo (enmeilogo.png, 96x16 — shared buffer)
        let (logo_pixels, logo_w, logo_h) = logo;
        if t >= 4.80 && logo_w > 0 && logo_h > 0 && logo_pixels.len() >= logo_w * logo_h {
            let logo_alpha = ((t - 4.80) / 1.80).clamp(0.0, 1.0) * 0.60 * master_fade;
            let logo_q8 = (logo_alpha * 256.0).round() as u32;

            if logo_q8 > 0 {
                let logo_dest_x = (fb_w.saturating_sub(logo_w)) / 2;
                let logo_dest_y = 485;
                let dy_end = logo_h.min(fb_h.saturating_sub(logo_dest_y));
                let dx_end = logo_w.min(fb_w.saturating_sub(logo_dest_x));

                for dy in 0..dy_end {
                    let dst_row = (logo_dest_y + dy) * fb_w + logo_dest_x;
                    let src_row = dy * logo_w;

                    for dx in 0..dx_end {
                        let px = logo_pixels[src_row + dx];
                        let na = (px >> 24) & 0xFF;
                        if na > 12 {
                            let na_q8 = na + (na >> 7);
                            let eff_q8 = (na_q8 * logo_q8) >> 8;
                            if eff_q8 > 0 {
                                fb[dst_row + dx] = blend_swar_q8(fb[dst_row + dx], px, eff_q8);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Branchless pure-integer SWAR Q8 alpha blend (`alpha_q8` in `0..=256`).
#[inline(always)]
pub fn blend_swar_q8(bg: u32, fg: u32, alpha_q8: u32) -> u32 {
    let a = alpha_q8.min(256);
    let inv_a = 256 - a;

    let rb = (((fg & 0x00FF_00FF) * a + (bg & 0x00FF_00FF) * inv_a + 0x0080_0080) >> 8)
        & 0x00FF_00FF;
    let g = (((fg & 0x0000_FF00) * a + (bg & 0x0000_FF00) * inv_a + 0x0000_8000) >> 8)
        & 0x0000_FF00;

    rb | g
}
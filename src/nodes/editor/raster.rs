//! THE SCRIBE // NODE 04: PURE-CPU FIXED-POINT INTEGER RASTERIZER
//! Centennial Standard 2098 | ENMEICORP Doneware Invariance
//!
//! High-Performance Blitter for x86_64, aarch64, and RISC-V:
//! - SWAR (SIMD Within A Register) 32-bit & 64-bit Dual-Pixel Alpha Blending.
//! - Infallible Bounds-Checked Pixel, Rect, and Line Compositing.
//! - Zero-Float 9-Slice LUT Ambient Drop-Shadow Generator for the Floating Plateau Desk.
//! - Precision Hairline and Dotted Stroke Blitters for A4 Rulers and Margins.
//! - Semi-Transparent Mineral Marker Highlighter Compositor.
//! - Fast Integer-Scaled Texture Blitter for Day/Night Desert Backdrops.
//! - Bounds-Hoisted Fontdue Glyph Coverage Alpha Blitter.

// =========================================================================
// 1. SWAR INTEGER COLOR BLENDING (32-BIT & 64-BIT DUAL-PIXEL, ZERO FLOAT)
// =========================================================================

/// Blends a foreground color over a background color using 32-bit SWAR integer math.
/// Alpha is an integer in [0, 256], where 0 is fully transparent and 256 is fully opaque.
#[inline(always)]
pub fn blend_swar(bg: u32, fg: u32, alpha: u32) -> u32 {
    let a = alpha.min(256);
    let inv_a = 256 - a;

    let rb = (((fg & 0x00FF00FF) * a) + ((bg & 0x00FF00FF) * inv_a)) >> 8;
    let g = (((fg & 0x0000FF00) * a) + ((bg & 0x0000FF00) * inv_a)) >> 8;

    (rb & 0x00FF00FF) | (g & 0x0000FF00)
}

/// Blends two colors using a standard 8-bit alpha [0, 255].
#[inline(always)]
pub fn blend_8bit(bg: u32, fg: u32, alpha_8: u8) -> u32 {
    let a = (alpha_8 as u32) + ((alpha_8 as u32) >> 7);
    blend_swar(bg, fg, a)
}

/// Blends a solid color across a mutable pixel span using 64-bit Dual-Pixel SWAR (2 pixels/iter).
#[inline(always)]
pub fn blend_span_swar_u64(span: &mut [u32], fg: u32, alpha: u32) {
    let a = alpha.min(256) as u64;
    if a == 0 {
        return;
    }
    if a == 256 {
        span.fill(fg & 0x00FFFFFF);
        return;
    }
    let inv_a = 256 - a;
    let fg_clean = (fg & 0x00FFFFFF) as u64;
    let fg2 = fg_clean | (fg_clean << 32);

    const RB_MASK64: u64 = 0x00FF_00FF_00FF_00FF;
    const G_MASK64: u64 = 0x0000_FF00_0000_FF00;

    let fg_rb_a = (fg2 & RB_MASK64) * a;
    let fg_g_a = (fg2 & G_MASK64) * a;

    let mut chunks = span.chunks_exact_mut(2);
    for pair in &mut chunks {
        let bg2 = (pair[0] as u64) | ((pair[1] as u64) << 32);
        let rb = (fg_rb_a + ((bg2 & RB_MASK64) * inv_a)) >> 8;
        let g = (fg_g_a + ((bg2 & G_MASK64) * inv_a)) >> 8;
        let out2 = (rb & RB_MASK64) | (g & G_MASK64);
        pair[0] = out2 as u32;
        pair[1] = (out2 >> 32) as u32;
    }

    let rem = chunks.into_remainder();
    if let Some(tail) = rem.first_mut() {
        *tail = blend_swar(*tail, fg, a as u32);
    }
}

// =========================================================================
// 2. BOUNDS-CHECKED PIXEL & PRIMITIVE ACCESSORS
// =========================================================================

#[inline(always)]
pub fn set_pixel(fb: &mut [u32], fb_w: usize, fb_h: usize, x: isize, y: isize, color: u32) {
    if x >= 0 && (x as usize) < fb_w && y >= 0 && (y as usize) < fb_h {
        let idx = (y as usize) * fb_w + (x as usize);
        if idx < fb.len() {
            fb[idx] = color;
        }
    }
}

#[inline(always)]
pub fn blend_pixel(
    fb: &mut [u32],
    fb_w: usize,
    fb_h: usize,
    x: isize,
    y: isize,
    color: u32,
    alpha: u8,
) {
    if alpha == 0 {
        return;
    }
    if x >= 0 && (x as usize) < fb_w && y >= 0 && (y as usize) < fb_h {
        let idx = (y as usize) * fb_w + (x as usize);
        if idx < fb.len() {
            fb[idx] = blend_8bit(fb[idx], color, alpha);
        }
    }
}

// =========================================================================
// 3. RECTANGLES, BORDERS & ZERO-FLOAT 9-SLICE SHADOWS
// =========================================================================

/// Fills a solid rectangle with strict clipping against viewport boundaries.
pub fn fill_rect(
    fb: &mut [u32],
    fb_w: usize,
    fb_h: usize,
    x: isize,
    y: isize,
    w: usize,
    h: usize,
    color: u32,
) {
    let x0 = x.max(0) as usize;
    let y0 = y.max(0) as usize;
    let x1 = ((x + w as isize).max(0) as usize).min(fb_w);
    let y1 = ((y + h as isize).max(0) as usize).min(fb_h);

    if x0 >= x1 || y0 >= y1 || fb.len() < y1 * fb_w {
        return;
    }

    for cy in y0..y1 {
        let row = cy * fb_w;
        fb[row + x0..row + x1].fill(color);
    }
}

/// Draws a crisp 1px rectangular wireframe border.
pub fn draw_rect_border(
    fb: &mut [u32],
    fb_w: usize,
    fb_h: usize,
    x: isize,
    y: isize,
    w: usize,
    h: usize,
    color: u32,
) {
    if w == 0 || h == 0 {
        return;
    }
    let x1 = x + w as isize - 1;
    let y1 = y + h as isize - 1;

    draw_hairline_h(fb, fb_w, fb_h, x, x1 + 1, y, color);
    if h > 1 {
        draw_hairline_h(fb, fb_w, fb_h, x, x1 + 1, y1, color);
    }
    draw_hairline_v(fb, fb_w, fb_h, x, y, y1 + 1, color);
    if w > 1 {
        draw_hairline_v(fb, fb_w, fb_h, x1, y, y1 + 1, color);
    }
}

const SHADOW_LUT_SCALE: usize = 64;

const fn int_sqrt(n: u32) -> u32 {
    if n < 2 {
        return n;
    }
    let mut x = n;
    let mut y = (x + 1) >> 1;
    while y < x {
        x = y;
        y = (x + n / x) >> 1;
    }
    x
}

const fn build_shadow_falloff_lut() -> [u32; SHADOW_LUT_SCALE + 1] {
    let mut lut = [0u32; SHADOW_LUT_SCALE + 1];
    let mut i = 0usize;
    while i <= SHADOW_LUT_SCALE {
        let inv = (SHADOW_LUT_SCALE - i) as u32;
        // Quadratic falloff: ((1 - d)^2 * 135) mapped to SWAR [0, 256]
        let alpha_8 = (inv * inv * 135) / ((SHADOW_LUT_SCALE * SHADOW_LUT_SCALE) as u32);
        lut[i] = alpha_8 + (alpha_8 >> 7);
        i += 1;
    }
    lut
}

const SHADOW_FALLOFF_LUT: [u32; SHADOW_LUT_SCALE + 1] = build_shadow_falloff_lut();

#[inline(always)]
fn shadow_alpha_1d(dist: isize, sm: isize) -> u32 {
    let d = dist.clamp(0, sm) as usize;
    let idx = (d * SHADOW_LUT_SCALE) / (sm as usize);
    SHADOW_FALLOFF_LUT[idx.min(SHADOW_LUT_SCALE)]
}

#[inline(always)]
fn blend_shadow_span(row_slice: &mut [u32], alpha_256: u32) {
    const SHADOW_COLOR: u32 = 0x000A_0A0C;
    blend_span_swar_u64(row_slice, SHADOW_COLOR, alpha_256);
}

/// Renders a zero-float, zero-interior-iteration ambient drop-shadow around a plateau.
pub fn draw_plateau_shadow(
    fb: &mut [u32],
    fb_w: usize,
    fb_h: usize,
    plateau_x: isize,
    plateau_y: isize,
    plateau_w: usize,
    plateau_h: usize,
    shadow_margin: usize,
) {
    if shadow_margin == 0 || fb_w == 0 || fb_h == 0 || fb.len() < fb_w * fb_h {
        return;
    }

    let sm = shadow_margin as isize;
    let sm_sq = (sm * sm) as u64;
    let x0 = plateau_x;
    let y0 = plateau_y;
    let x1 = plateau_x + plateau_w as isize;
    let y1 = plateau_y + plateau_h as isize;

    let inner_x0 = x0.clamp(0, fb_w as isize) as usize;
    let inner_x1 = x1.clamp(0, fb_w as isize) as usize;
    let inner_y0 = y0.clamp(0, fb_h as isize) as usize;
    let inner_y1 = y1.clamp(0, fb_h as isize) as usize;

    // 1. Top & Bottom edge bands (64-bit Dual-Pixel SWAR, constant alpha per scanline)
    if inner_x0 < inner_x1 {
        let top_y0 = (y0 - sm).max(0) as usize;
        let top_y1 = y0.clamp(0, fb_h as isize) as usize;
        for py in top_y0..top_y1 {
            let a = shadow_alpha_1d(y0 - py as isize, sm);
            let row = py * fb_w;
            blend_shadow_span(&mut fb[row + inner_x0..row + inner_x1], a);
        }

        let bot_y0 = y1.clamp(0, fb_h as isize) as usize;
        let bot_y1 = (y1 + sm).min(fb_h as isize) as usize;
        for py in bot_y0..bot_y1 {
            let a = shadow_alpha_1d(py as isize - y1 + 1, sm);
            let row = py * fb_w;
            blend_shadow_span(&mut fb[row + inner_x0..row + inner_x1], a);
        }
    }

    // 2. Left & Right edge bands (precompute 1D column alphas once outside the row loop)
    if inner_y0 < inner_y1 {
        let left_x0 = (x0 - sm).max(0) as usize;
        let left_x1 = x0.clamp(0, fb_w as isize) as usize;
        let right_x0 = x1.clamp(0, fb_w as isize) as usize;
        let right_x1 = (x1 + sm).min(fb_w as isize) as usize;

        const SHADOW_COLOR: u32 = 0x000A_0A0C;
        const MAX_STACK_MARGIN: usize = 64;

        let left_len = left_x1.saturating_sub(left_x0);
        let right_len = right_x1.saturating_sub(right_x0);

        if left_len <= MAX_STACK_MARGIN && right_len <= MAX_STACK_MARGIN {
            let mut left_alphas = [0u32; MAX_STACK_MARGIN];
            for (i, slot) in left_alphas[..left_len].iter_mut().enumerate() {
                *slot = shadow_alpha_1d(x0 - (left_x0 + i) as isize, sm);
            }
            let mut right_alphas = [0u32; MAX_STACK_MARGIN];
            for (i, slot) in right_alphas[..right_len].iter_mut().enumerate() {
                *slot = shadow_alpha_1d((right_x0 + i) as isize - x1 + 1, sm);
            }

            for py in inner_y0..inner_y1 {
                let row = py * fb_w;
                if left_len > 0 {
                    let dst = &mut fb[row + left_x0..row + left_x1];
                    for (px, &a) in dst.iter_mut().zip(left_alphas[..left_len].iter()) {
                        if a > 0 {
                            *px = blend_swar(*px, SHADOW_COLOR, a);
                        }
                    }
                }
                if right_len > 0 {
                    let dst = &mut fb[row + right_x0..row + right_x1];
                    for (px, &a) in dst.iter_mut().zip(right_alphas[..right_len].iter()) {
                        if a > 0 {
                            *px = blend_swar(*px, SHADOW_COLOR, a);
                        }
                    }
                }
            }
        } else {
            for py in inner_y0..inner_y1 {
                let row = py * fb_w;
                for px in left_x0..left_x1 {
                    let a = shadow_alpha_1d(x0 - px as isize, sm);
                    if a > 0 {
                        fb[row + px] = blend_swar(fb[row + px], SHADOW_COLOR, a);
                    }
                }
                for px in right_x0..right_x1 {
                    let a = shadow_alpha_1d(px as isize - x1 + 1, sm);
                    if a > 0 {
                        fb[row + px] = blend_swar(fb[row + px], SHADOW_COLOR, a);
                    }
                }
            }
        }
    }

    // 3. Four sm×sm corner tiles (pure integer isqrt -> LUT)
    let corner_rects = [
        (
            (x0 - sm).max(0) as usize,
            x0.clamp(0, fb_w as isize) as usize,
            (y0 - sm).max(0) as usize,
            y0.clamp(0, fb_h as isize) as usize,
        ),
        (
            x1.clamp(0, fb_w as isize) as usize,
            (x1 + sm).min(fb_w as isize) as usize,
            (y0 - sm).max(0) as usize,
            y0.clamp(0, fb_h as isize) as usize,
        ),
        (
            (x0 - sm).max(0) as usize,
            x0.clamp(0, fb_w as isize) as usize,
            y1.clamp(0, fb_h as isize) as usize,
            (y1 + sm).min(fb_h as isize) as usize,
        ),
        (
            x1.clamp(0, fb_w as isize) as usize,
            (x1 + sm).min(fb_w as isize) as usize,
            y1.clamp(0, fb_h as isize) as usize,
            (y1 + sm).min(fb_h as isize) as usize,
        ),
    ];

    const SHADOW_COLOR: u32 = 0x000A_0A0C;
    for (cx0, cx1, cy0, cy1) in corner_rects {
        if cx0 >= cx1 || cy0 >= cy1 {
            continue;
        }
        for py in cy0..cy1 {
            let dy = if (py as isize) < y0 {
                y0 - py as isize
            } else {
                py as isize - y1 + 1
            };
            let dy_sq = (dy * dy) as u64;
            let row = py * fb_w;
            for px in cx0..cx1 {
                let dx = if (px as isize) < x0 {
                    x0 - px as isize
                } else {
                    px as isize - x1 + 1
                };
                let dist_sq = (dx * dx) as u64 + dy_sq;
                if dist_sq < sm_sq {
                    let scaled_sq =
                        ((dist_sq * ((SHADOW_LUT_SCALE * SHADOW_LUT_SCALE) as u64)) / sm_sq) as u32;
                    let idx = (int_sqrt(scaled_sq) as usize).min(SHADOW_LUT_SCALE);
                    let a = SHADOW_FALLOFF_LUT[idx];
                    if a > 0 {
                        fb[row + px] = blend_swar(fb[row + px], SHADOW_COLOR, a);
                    }
                }
            }
        }
    }
}

// =========================================================================
// 4. PRECISION RULER LINES & DOTTED MARGINS
// =========================================================================

#[inline(always)]
pub fn draw_hairline_h(
    fb: &mut [u32],
    fb_w: usize,
    fb_h: usize,
    x0: isize,
    x1: isize,
    y: isize,
    color: u32,
) {
    if y < 0 || (y as usize) >= fb_h {
        return;
    }
    let min_x = x0.max(0).min(fb_w as isize) as usize;
    let max_x = x1.max(0).min(fb_w as isize) as usize;
    if min_x >= max_x {
        return;
    }
    let row = (y as usize) * fb_w;
    if row + max_x <= fb.len() {
        fb[row + min_x..row + max_x].fill(color);
    }
}

#[inline(always)]
pub fn draw_hairline_v(
    fb: &mut [u32],
    fb_w: usize,
    fb_h: usize,
    x: isize,
    y0: isize,
    y1: isize,
    color: u32,
) {
    if x < 0 || (x as usize) >= fb_w {
        return;
    }
    let min_y = y0.max(0).min(fb_h as isize) as usize;
    let max_y = y1.max(0).min(fb_h as isize) as usize;
    if min_y >= max_y || fb.len() < max_y * fb_w {
        return;
    }
    let col = x as usize;
    for y in min_y..max_y {
        fb[y * fb_w + col] = color;
    }
}

pub fn draw_dotted_h(
    fb: &mut [u32],
    fb_w: usize,
    fb_h: usize,
    x0: isize,
    x1: isize,
    y: isize,
    color: u32,
    dot_stride: usize,
) {
    if y < 0 || (y as usize) >= fb_h || dot_stride == 0 {
        return;
    }
    let min_x = x0.max(0).min(fb_w as isize) as usize;
    let max_x = x1.max(0).min(fb_w as isize) as usize;
    if min_x >= max_x {
        return;
    }
    let row = (y as usize) * fb_w;
    if row + max_x > fb.len() {
        return;
    }
    let span = &mut fb[row + min_x..row + max_x];
    for (i, px) in span.iter_mut().enumerate() {
        if ((min_x + i) / dot_stride) & 1 == 0 {
            *px = color;
        }
    }
}

pub fn draw_dotted_v(
    fb: &mut [u32],
    fb_w: usize,
    fb_h: usize,
    x: isize,
    y0: isize,
    y1: isize,
    color: u32,
    dot_stride: usize,
) {
    if x < 0 || (x as usize) >= fb_w || dot_stride == 0 {
        return;
    }
    let min_y = y0.max(0).min(fb_h as isize) as usize;
    let max_y = y1.max(0).min(fb_h as isize) as usize;
    if min_y >= max_y || fb.len() < max_y * fb_w {
        return;
    }
    let col = x as usize;
    for y in min_y..max_y {
        if (y / dot_stride) & 1 == 0 {
            fb[y * fb_w + col] = color;
        }
    }
}

// =========================================================================
// 5. IN-PLACE MINERAL MARKER HIGHLIGHTER
// =========================================================================

pub fn apply_marker_highlight(
    fb: &mut [u32],
    fb_w: usize,
    fb_h: usize,
    x: isize,
    y: isize,
    w: usize,
    h: usize,
    marker_color: u32,
    alpha: u8,
) {
    let x0 = x.max(0) as usize;
    let y0 = y.max(0) as usize;
    let x1 = ((x + w as isize).max(0) as usize).min(fb_w);
    let y1 = ((y + h as isize).max(0) as usize).min(fb_h);

    if x0 >= x1 || y0 >= y1 || fb.len() < y1 * fb_w {
        return;
    }

    let a = (alpha as u32) + ((alpha as u32) >> 7);
    for cy in y0..y1 {
        let row = cy * fb_w;
        blend_span_swar_u64(&mut fb[row + x0..row + x1], marker_color, a);
    }
}

// =========================================================================
// 6. FAST BACKGROUND TEXTURE BLITTER (DAY / NIGHT DESERT ASSETS)
// =========================================================================

pub fn blit_backdrop_scaled(
    fb: &mut [u32],
    fb_w: usize,
    fb_h: usize,
    src: &[u32],
    src_w: usize,
    src_h: usize,
) {
    if fb_w == 0
        || fb_h == 0
        || src_w == 0
        || src_h == 0
        || fb.len() < fb_w * fb_h
        || src.len() < src_w * src_h
    {
        return;
    }

    if fb_w == src_w && fb_h == src_h {
        let count = fb_w * fb_h;
        fb[..count].copy_from_slice(&src[..count]);
        return;
    }

    let step_x = ((src_w << 16) / fb_w) as u32;
    let step_y = ((src_h << 16) / fb_h) as u32;
    let max_sx = src_w - 1;
    let max_sy = src_h - 1;

    let mut src_fp_y = 0u32;
    for y in 0..fb_h {
        let sy = ((src_fp_y >> 16) as usize).min(max_sy);
        let dst_row = &mut fb[y * fb_w..(y + 1) * fb_w];
        let src_row = &src[sy * src_w..(sy + 1) * src_w];

        let mut src_fp_x = 0u32;
        for px in dst_row.iter_mut() {
            let sx = ((src_fp_x >> 16) as usize).min(max_sx);
            *px = src_row[sx];
            src_fp_x = src_fp_x.wrapping_add(step_x);
        }
        src_fp_y = src_fp_y.wrapping_add(step_y);
    }
}

// =========================================================================
// 7. FONTDUE GLYPH COMPOSITOR (BOUNDS-HOISTED + OPAQUE FAST-PATH)
// =========================================================================

pub fn blit_glyph_coverage(
    fb: &mut [u32],
    fb_w: usize,
    fb_h: usize,
    bitmap: &[u8],
    bmp_w: usize,
    bmp_h: usize,
    gx: isize,
    gy: isize,
    color: u32,
) {
    if bmp_w == 0 || bmp_h == 0 || fb.len() < fb_w * fb_h || bitmap.len() < bmp_w * bmp_h {
        return;
    }

    let row_start = (-gy).max(0) as usize;
    let row_end = ((fb_h as isize - gy).min(bmp_h as isize)).max(0) as usize;
    let col_start = (-gx).max(0) as usize;
    let col_end = ((fb_w as isize - gx).min(bmp_w as isize)).max(0) as usize;

    if row_start >= row_end || col_start >= col_end {
        return;
    }

    let dst_x0 = (gx + col_start as isize) as usize;
    let dst_x1 = (gx + col_end as isize) as usize;
    let solid = color & 0x00FFFFFF;

    for row in row_start..row_end {
        let py = (gy + row as isize) as usize;
        let dst_slice = &mut fb[py * fb_w + dst_x0..py * fb_w + dst_x1];
        let src_slice = &bitmap[row * bmp_w + col_start..row * bmp_w + col_end];

        for (dst_px, &cov) in dst_slice.iter_mut().zip(src_slice.iter()) {
            if cov >= 254 {
                *dst_px = solid;
            } else if cov > 2 {
                *dst_px = blend_8bit(*dst_px, solid, cov);
            }
        }
    }
}
//! THE SCRIBE // NODE 05: MULTI-RUN ATTRIBUTED TYPOGRAPHY & ILLUMINATION ENGINE
//! Centennial Standard 2098 | ENMEICORP Doneware Invariance
//!
//! Autonomous Sovereign Rich Text & Paged Illumination Processing Engine:
//! - Pre-Scaled Plate Mip Cache with AVX2/rep-movsb Fast Path for Opaque Plates.
//! - Alpha Click-Through Hit-Testing (Passes clicks through transparent air).
//! - Velvet-Gamma Optical Perceptual Compositing via L1-Resident Const LUTs + Stem Darkening.
//! - Contiguous-Arena Glyph Raster Cache (Zero Per-Frame Spline Rasterization / Heap Allocs).
//! - Strict 8-Handle Affine Transform & 3mm Bleed Envelope Rig.
//! - Knuthian Medieval Illumination Text-Wrapping with Per-Line Max-Point Metrics.
//! - Multi-Line Emergency Character Chunking for Unbroken Runaway Strings.
//! - Subpixel Morphological Synthetic Bold & Shear Oblique for Missing Cuts.
//! - Double-Enter LaTeX List Disengagement.

use fontdue::{Font, FontSettings, Metrics};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;
use super::desk::{INKS_DAY, INKS_NIGHT, MathSymbol, PaperGeometry, TextAlign};
use super::raster::{
    blend_8bit, blit_glyph_coverage, draw_hairline_h, draw_hairline_v, draw_rect_border, fill_rect,
};

// =========================================================================
// VELVET-GAMMA OPTICAL PERCEPTUAL BLENDING (L1-RESIDENT CONST LUTS)
// =========================================================================

const fn build_gamma_sqr_lut() -> [u16; 256] {
    let mut lut = [0u16; 256];
    let mut i = 0usize;
    while i < 256 {
        lut[i] = (i * i) as u16;
        i += 1;
    }
    lut
}

const fn const_isqrt_round(n: u32) -> u8 {
    if n == 0 {
        return 0;
    }
    let mut x = n;
    let mut y = (x + 1) >> 1;
    while y < x {
        x = y;
        y = (x + n / x) >> 1;
    }
    let r = if x * x + x < n { x + 1 } else { x };
    if r > 255 { 255 } else { r as u8 }
}

const fn build_lin_to_srgb_lut() -> [u8; 4096] {
    let mut lut = [0u8; 4096];
    let mut i = 1usize;
    while i < 4096 {
        lut[i] = const_isqrt_round(((i as u32) << 4) + 8);
        i += 1;
    }
    lut
}

const fn build_dark_ink_cov_lut() -> [u8; 256] {
    let mut lut = [0u8; 256];
    let mut i = 0usize;
    while i < 256 {
        // Perceptual stem-darkening (~1.45 effective gamma) for dark ink on light paper
        let boost = (i * (255 - i) * 90) / 65025;
        let v = i + boost;
        lut[i] = if v > 255 { 255 } else { v as u8 };
        i += 1;
    }
    lut
}

const GAMMA_SQR: [u16; 256] = build_gamma_sqr_lut();
const LIN_TO_SRGB: [u8; 4096] = build_lin_to_srgb_lut();
const DARK_INK_COV: [u8; 256] = build_dark_ink_cov_lut();

pub struct GammaLut;

impl GammaLut {
    #[inline(always)]
    pub fn is_dark_ink(fg: u32) -> bool {
        let r = (fg >> 16) & 0xFF;
        let g = (fg >> 8) & 0xFF;
        let b = fg & 0xFF;
        ((r * 77 + g * 150 + b * 29) >> 8) < 140
    }

    #[inline(always)]
    pub fn blend_gamma(bg: u32, fg: u32, cov: u8) -> u32 {
        if cov == 0 {
            return bg;
        }
        if cov >= 254 {
            return fg;
        }
        let fg_r2 = GAMMA_SQR[((fg >> 16) & 0xFF) as usize] as u32;
        let fg_g2 = GAMMA_SQR[((fg >> 8) & 0xFF) as usize] as u32;
        let fg_b2 = GAMMA_SQR[(fg & 0xFF) as usize] as u32;
        Self::blend_gamma_precomputed(bg, fg, fg_r2, fg_g2, fg_b2, cov)
    }

    #[inline(always)]
    pub fn blend_gamma_precomputed(
        bg: u32,
        fg: u32,
        fg_r2: u32,
        fg_g2: u32,
        fg_b2: u32,
        cov: u8,
    ) -> u32 {
        if cov >= 254 {
            return fg;
        }
        let a = (cov as u32) + ((cov as u32) >> 7);
        let inv_a = 256 - a;

        let bg_r2 = GAMMA_SQR[((bg >> 16) & 0xFF) as usize] as u32;
        let bg_g2 = GAMMA_SQR[((bg >> 8) & 0xFF) as usize] as u32;
        let bg_b2 = GAMMA_SQR[(bg & 0xFF) as usize] as u32;

        let r = LIN_TO_SRGB[((fg_r2 * a + bg_r2 * inv_a) >> 12).min(4095) as usize] as u32;
        let g = LIN_TO_SRGB[((fg_g2 * a + bg_g2 * inv_a) >> 12).min(4095) as usize] as u32;
        let b = LIN_TO_SRGB[((fg_b2 * a + bg_b2 * inv_a) >> 12).min(4095) as usize] as u32;

        (r << 16) | (g << 8) | b
    }
}

// =========================================================================
// CONTIGUOUS-ARENA GLYPH COVERAGE CACHE
// =========================================================================

const MAX_GLYPH_CACHE_ENTRIES: usize = 4096;
const MAX_GLYPH_ARENA_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphCacheKey {
    family: FontFamily,
    is_bold: bool,
    is_italic: bool,
    ch: char,
    size_bits: u32,
}

#[derive(Clone, Copy)]
struct CachedGlyphEntry {
    metrics: Metrics,
    offset: usize,
    len: usize,
}

pub struct GlyphCache {
    entries: HashMap<GlyphCacheKey, CachedGlyphEntry>,
    arena: Vec<u8>,
}

impl Default for GlyphCache {
    fn default() -> Self {
        Self::new()
    }
}

impl GlyphCache {
    pub fn new() -> Self {
        Self {
            entries: HashMap::with_capacity(512),
            arena: Vec::with_capacity(64 * 1024),
        }
    }

    #[inline]
    pub fn get_or_rasterize(
        &mut self,
        font: &Font,
        family: FontFamily,
        is_bold: bool,
        is_italic: bool,
        ch: char,
        size_pt: f32,
    ) -> (Metrics, &[u8]) {
        let key = GlyphCacheKey {
            family,
            is_bold,
            is_italic,
            ch,
            size_bits: size_pt.to_bits(),
        };

        if !self.entries.contains_key(&key) {
            if self.entries.len() >= MAX_GLYPH_CACHE_ENTRIES
                || self.arena.len() >= MAX_GLYPH_ARENA_BYTES
            {
                self.entries.clear();
                self.arena.clear();
            }
            let (metrics, bitmap) = font.rasterize(ch, size_pt);
            let offset = self.arena.len();
            let len = bitmap.len();
            self.arena.extend_from_slice(&bitmap);
            self.entries.insert(key, CachedGlyphEntry { metrics, offset, len });
        }

        let entry = self.entries[&key];
        (entry.metrics, &self.arena[entry.offset..entry.offset + entry.len])
    }

    /// Zero-allocation cached UI text renderer shared by Desk, Rulers, Dropdowns, and Modals.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn draw_ui_text(
        &mut self,
        fb: &mut [u32],
        fb_w: usize,
        fb_h: usize,
        font: &Font,
        text: &str,
        x: isize,
        baseline_y: isize,
        px_size: f32,
        color: u32,
    ) {
        let mut pen_x = x as f32;
        for ch in text.chars() {
            let (metrics, bitmap) =
                self.get_or_rasterize(font, FontFamily::InterUI, false, false, ch, px_size);
            if metrics.width > 0 && metrics.height > 0 {
                let gx = (pen_x + metrics.xmin as f32).round() as isize;
                let gy = baseline_y - (metrics.ymin + metrics.height as i32) as isize;
                blit_glyph_coverage(
                    fb,
                    fb_w,
                    fb_h,
                    bitmap,
                    metrics.width,
                    metrics.height,
                    gx,
                    gy,
                    color,
                );
            }
            pen_x += metrics.advance_width;
        }
    }
}

// =========================================================================
// 26-FONT LEAN FOUNDRY & FAMILIES
// =========================================================================

pub struct Foundry {
    pub spectral_reg: Font,
    pub spectral_bold: Font,
    pub spectral_italic: Font,
    pub spectral_bold_italic: Font,

    pub vollkorn_reg: Font,
    pub vollkorn_bold: Font,
    pub vollkorn_italic: Font,
    pub vollkorn_bold_italic: Font,

    pub ebgaramond_reg: Font,
    pub ebgaramond_bold: Font,
    pub ebgaramond_italic: Font,
    pub ebgaramond_bold_italic: Font,

    pub cardo_reg: Font,
    pub cardo_bold: Font,
    pub cardo_italic: Font,

    pub courier_reg: Font,
    pub courier_bold: Font,
    pub courier_italic: Font,
    pub courier_bold_italic: Font,

    pub mono_reg: Font,
    pub mono_bold: Font,
    pub mono_italic: Font,

    pub inter_reg: Font,
    pub inter_bold: Font,
    pub inter_italic: Font,

    pub newcm_math: Font,
}

impl Foundry {
    pub fn load() -> Self {
        macro_rules! load_font {
            ($bytes:expr, $name:expr) => {
                Font::from_bytes($bytes, FontSettings::default())
                    .expect(concat!("Failed to load font: ", $name))
            };
        }
        Self {
            spectral_reg: load_font!(FONT_SPECTRAL_REG, "Spectral-Regular"),
            spectral_bold: load_font!(FONT_SPECTRAL_BOLD, "Spectral-Bold"),
            spectral_italic: load_font!(FONT_SPECTRAL_ITALIC, "Spectral-Italic"),
            spectral_bold_italic: load_font!(FONT_SPECTRAL_BOLD_ITALIC, "Spectral-BoldItalic"),
            vollkorn_reg: load_font!(FONT_VOLLKORN_REG, "Vollkorn-Regular"),
            vollkorn_bold: load_font!(FONT_VOLLKORN_BOLD, "Vollkorn-Bold"),
            vollkorn_italic: load_font!(FONT_VOLLKORN_ITALIC, "Vollkorn-Italic"),
            vollkorn_bold_italic: load_font!(FONT_VOLLKORN_BOLD_ITALIC, "Vollkorn-BoldItalic"),
            ebgaramond_reg: load_font!(FONT_EBGARAMOND_REG, "EBGaramond-Regular"),
            ebgaramond_bold: load_font!(FONT_EBGARAMOND_BOLD, "EBGaramond-Bold"),
            ebgaramond_italic: load_font!(FONT_EBGARAMOND_ITALIC, "EBGaramond-Italic"),
            ebgaramond_bold_italic: load_font!(FONT_EBGARAMOND_BOLD_ITALIC, "EBGaramond-BoldItalic"),
            cardo_reg: load_font!(FONT_CARDO_REG, "Cardo-Regular"),
            cardo_bold: load_font!(FONT_CARDO_BOLD, "Cardo-Bold"),
            cardo_italic: load_font!(FONT_CARDO_ITALIC, "Cardo-Italic"),
            courier_reg: load_font!(FONT_COURIER_REG, "CourierPrime-Regular"),
            courier_bold: load_font!(FONT_COURIER_BOLD, "CourierPrime-Bold"),
            courier_italic: load_font!(FONT_COURIER_ITALIC, "CourierPrime-Italic"),
            courier_bold_italic: load_font!(FONT_COURIER_BOLD_ITALIC, "CourierPrime-BoldItalic"),
            mono_reg: load_font!(FONT_MONO_REG, "JetBrainsMono-Regular"),
            mono_bold: load_font!(FONT_MONO_BOLD, "JetBrainsMono-Bold"),
            mono_italic: load_font!(FONT_MONO_ITALIC, "JetBrainsMono-Italic"),
            inter_reg: load_font!(FONT_INTER_REG, "Inter-Regular"),
            inter_bold: load_font!(FONT_INTER_BOLD, "Inter-Bold"),
            inter_italic: load_font!(FONT_INTER_ITALIC, "Inter-Italic"),
            newcm_math: load_font!(FONT_NEWCM_MATH, "NewCMMath-Book"),
        }
    }

    pub fn raw_bytes(
        family: FontFamily,
        is_bold: bool,
        is_italic: bool,
    ) -> (&'static [u8], &'static str) {
        match family {
            FontFamily::Spectral => match (is_bold, is_italic) {
                (true, true) => (FONT_SPECTRAL_BOLD_ITALIC, "Spectral-BoldItalic"),
                (true, false) => (FONT_SPECTRAL_BOLD, "Spectral-Bold"),
                (false, true) => (FONT_SPECTRAL_ITALIC, "Spectral-Italic"),
                (false, false) => (FONT_SPECTRAL_REG, "Spectral-Regular"),
            },
            FontFamily::Vollkorn => match (is_bold, is_italic) {
                (true, true) => (FONT_VOLLKORN_BOLD_ITALIC, "Vollkorn-BoldItalic"),
                (true, false) => (FONT_VOLLKORN_BOLD, "Vollkorn-Bold"),
                (false, true) => (FONT_VOLLKORN_ITALIC, "Vollkorn-Italic"),
                (false, false) => (FONT_VOLLKORN_REG, "Vollkorn-Regular"),
            },
            FontFamily::EBGaramond => match (is_bold, is_italic) {
                (true, true) => (FONT_EBGARAMOND_BOLD_ITALIC, "EBGaramond-BoldItalic"),
                (true, false) => (FONT_EBGARAMOND_BOLD, "EBGaramond-Bold"),
                (false, true) => (FONT_EBGARAMOND_ITALIC, "EBGaramond-Italic"),
                (false, false) => (FONT_EBGARAMOND_REG, "EBGaramond-Regular"),
            },
            FontFamily::Cardo => match (is_bold, is_italic) {
                (true, _) => (FONT_CARDO_BOLD, "Cardo-Bold"),
                (false, true) => (FONT_CARDO_ITALIC, "Cardo-Italic"),
                (false, false) => (FONT_CARDO_REG, "Cardo-Regular"),
            },
            FontFamily::CourierPrime => match (is_bold, is_italic) {
                (true, true) => (FONT_COURIER_BOLD_ITALIC, "CourierPrime-BoldItalic"),
                (true, false) => (FONT_COURIER_BOLD, "CourierPrime-Bold"),
                (false, true) => (FONT_COURIER_ITALIC, "CourierPrime-Italic"),
                (false, false) => (FONT_COURIER_REG, "CourierPrime-Regular"),
            },
            FontFamily::JetBrainsMono => match (is_bold, is_italic) {
                (true, _) => (FONT_MONO_BOLD, "JetBrainsMono-Bold"),
                (false, true) => (FONT_MONO_ITALIC, "JetBrainsMono-Italic"),
                (false, false) => (FONT_MONO_REG, "JetBrainsMono-Regular"),
            },
            FontFamily::InterUI => match (is_bold, is_italic) {
                (true, _) => (FONT_INTER_BOLD, "Inter-Bold"),
                (false, true) => (FONT_INTER_ITALIC, "Inter-Italic"),
                (false, false) => (FONT_INTER_REG, "Inter-Regular"),
            },
            FontFamily::NewCMMath => (FONT_NEWCM_MATH, "NewCMMath-Book"),
        }
    }
}

const FONT_SPECTRAL_REG: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/Spectral-Regular.ttf"));
const FONT_SPECTRAL_BOLD: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/Spectral-Bold.ttf"));
const FONT_SPECTRAL_ITALIC: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/Spectral-Italic.ttf"));
const FONT_SPECTRAL_BOLD_ITALIC: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/Spectral-BoldItalic.ttf"));
const FONT_VOLLKORN_REG: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/Vollkorn-Regular.ttf"));
const FONT_VOLLKORN_BOLD: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/Vollkorn-Bold.ttf"));
const FONT_VOLLKORN_ITALIC: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/Vollkorn-Italic.ttf"));
const FONT_VOLLKORN_BOLD_ITALIC: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/Vollkorn-BoldItalic.ttf"));
const FONT_EBGARAMOND_REG: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/EBGaramond-Regular.ttf"));
const FONT_EBGARAMOND_BOLD: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/EBGaramond-Bold.ttf"));
const FONT_EBGARAMOND_ITALIC: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/EBGaramond-Italic.ttf"));
const FONT_EBGARAMOND_BOLD_ITALIC: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/EBGaramond-BoldItalic.ttf"));
const FONT_CARDO_REG: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/Cardo-Regular.ttf"));
const FONT_CARDO_BOLD: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/Cardo-Bold.ttf"));
const FONT_CARDO_ITALIC: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/Cardo-Italic.ttf"));
const FONT_COURIER_REG: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/CourierPrime-Regular.ttf"));
const FONT_COURIER_BOLD: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/CourierPrime-Bold.ttf"));
const FONT_COURIER_ITALIC: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/CourierPrime-Italic.ttf"));
const FONT_COURIER_BOLD_ITALIC: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/CourierPrime-BoldItalic.ttf"));
const FONT_MONO_REG: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/JetBrainsMono-Regular.ttf"));
const FONT_MONO_BOLD: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/JetBrainsMono-Bold.ttf"));
const FONT_MONO_ITALIC: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/JetBrainsMono-Italic.ttf"));
const FONT_INTER_REG: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/Inter-Regular.ttf"));
const FONT_INTER_BOLD: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/Inter-Bold.ttf"));
const FONT_INTER_ITALIC: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/Inter-Italic.ttf"));
const FONT_NEWCM_MATH: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/NewCMMath-Book.otf"));

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontFamily {
    Spectral,
    Vollkorn,
    EBGaramond,
    Cardo,
    CourierPrime,
    JetBrainsMono,
    InterUI,
    NewCMMath,
}

impl FontFamily {
    #[inline(always)]
    pub fn is_monospace(self) -> bool {
        matches!(self, FontFamily::CourierPrime | FontFamily::JetBrainsMono)
    }
}

pub struct FontSet<'a> {
    pub foundry: &'a Foundry,
}

impl<'a> FontSet<'a> {
    /// Returns `(font_face, needs_synth_bold, needs_synth_slant)`.
    pub fn resolve(
        &self,
        family: FontFamily,
        is_bold: bool,
        is_italic: bool,
    ) -> (&'a Font, bool, bool) {
        match family {
            FontFamily::Spectral => match (is_bold, is_italic) {
                (true, true) => (&self.foundry.spectral_bold_italic, false, false),
                (true, false) => (&self.foundry.spectral_bold, false, false),
                (false, true) => (&self.foundry.spectral_italic, false, false),
                (false, false) => (&self.foundry.spectral_reg, false, false),
            },
            FontFamily::Vollkorn => match (is_bold, is_italic) {
                (true, true) => (&self.foundry.vollkorn_bold_italic, false, false),
                (true, false) => (&self.foundry.vollkorn_bold, false, false),
                (false, true) => (&self.foundry.vollkorn_italic, false, false),
                (false, false) => (&self.foundry.vollkorn_reg, false, false),
            },
            FontFamily::EBGaramond => match (is_bold, is_italic) {
                (true, true) => (&self.foundry.ebgaramond_bold_italic, false, false),
                (true, false) => (&self.foundry.ebgaramond_bold, false, false),
                (false, true) => (&self.foundry.ebgaramond_italic, false, false),
                (false, false) => (&self.foundry.ebgaramond_reg, false, false),
            },
            FontFamily::Cardo => match (is_bold, is_italic) {
                (true, true) => (&self.foundry.cardo_bold, false, true),
                (true, false) => (&self.foundry.cardo_bold, false, false),
                (false, true) => (&self.foundry.cardo_italic, false, false),
                (false, false) => (&self.foundry.cardo_reg, false, false),
            },
            FontFamily::CourierPrime => match (is_bold, is_italic) {
                (true, true) => (&self.foundry.courier_bold_italic, false, false),
                (true, false) => (&self.foundry.courier_bold, false, false),
                (false, true) => (&self.foundry.courier_italic, false, false),
                (false, false) => (&self.foundry.courier_reg, false, false),
            },
            FontFamily::JetBrainsMono => match (is_bold, is_italic) {
                (true, true) => (&self.foundry.mono_bold, false, true),
                (true, false) => (&self.foundry.mono_bold, false, false),
                (false, true) => (&self.foundry.mono_italic, false, false),
                (false, false) => (&self.foundry.mono_reg, false, false),
            },
            FontFamily::InterUI => match (is_bold, is_italic) {
                (true, true) => (&self.foundry.inter_bold, false, true),
                (true, false) => (&self.foundry.inter_bold, false, false),
                (false, true) => (&self.foundry.inter_italic, false, false),
                (false, false) => (&self.foundry.inter_reg, false, false),
            },
            FontFamily::NewCMMath => (&self.foundry.newcm_math, is_bold, is_italic),
        }
    }

    pub fn route_for_char(&self, ch: char) -> FontFamily {
        let code = ch as u32;
        match code {
            0x0370..=0x03FF => FontFamily::NewCMMath,
            0x0400..=0x04FF | 0x0500..=0x052F | 0x2DE0..=0x2DFF | 0xA640..=0xA69F => {
                FontFamily::EBGaramond
            }
            0x1F00..=0x1FFF => FontFamily::Cardo,
            0x2070..=0x209F
            | 0x2190..=0x22FF
            | 0x27C0..=0x27EF
            | 0x2980..=0x29FF
            | 0x1D400..=0x1D7FF => FontFamily::NewCMMath,
            _ => FontFamily::Spectral,
        }
    }
}

#[inline(always)]
fn synth_bold_px(size_pt: f32) -> f32 {
    (size_pt * 0.055).clamp(0.75, 2.25)
}

// =========================================================================
// PARAGRAPH STRUCTURE & ILLUMINATED PLATES
// =========================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListKind {
    None,
    Bullet,
    Numbered(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageWrapMode {
    FloatLeft,
    FloatRight,
    BlockCenter,
}

#[derive(Clone)]
pub struct EmbeddedPlate {
    pub id: u64,
    pub page_index: usize,
    pub rel_x: f32,
    pub rel_y: f32,
    pub width: f32,
    pub height: f32,
    pub wrap: ImageWrapMode,
    pub pixels: Arc<[u32]>,
    pub img_w: usize,
    pub img_h: usize,
}

struct CachedPlateMip {
    src_ref: Arc<[u32]>,
    pw: usize,
    ph: usize,
    all_opaque: bool,
    pixels: Vec<u32>,
}

// =========================================================================
// ATTRIBUTED TEXT RUNS & CANONICAL BUFFER
// =========================================================================

#[derive(Debug, Clone, PartialEq)]
pub struct TextRun {
    pub start: usize,
    pub end: usize,
    pub font_family: FontFamily,
    pub size_pt: f32,
    pub color: u32,
    pub is_bold: bool,
    pub is_italic: bool,
}

impl TextRun {
    #[inline(always)]
    pub fn matches_style(
        &self,
        family: FontFamily,
        size_pt: f32,
        color: u32,
        is_bold: bool,
        is_italic: bool,
    ) -> bool {
        self.font_family == family
            && (self.size_pt - size_pt).abs() < 0.01
            && self.color == color
            && self.is_bold == is_bold
            && self.is_italic == is_italic
    }
}

#[derive(Clone)]
pub struct AttributedBuffer {
    pub text: String,
    pub runs: Vec<TextRun>,
    pub paragraph_aligns: Vec<(usize, TextAlign)>,
}

impl Default for AttributedBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl AttributedBuffer {
    pub fn new() -> Self {
        Self {
            text: String::new(),
            runs: Vec::new(),
            paragraph_aligns: vec![(0, TextAlign::Left)],
        }
    }

    pub fn alignment_at_offset(&self, offset: usize) -> TextAlign {
        let mut cur = TextAlign::Left;
        for &(start, align) in &self.paragraph_aligns {
            if start <= offset {
                cur = align;
            } else {
                break;
            }
        }
        cur
    }

    fn normalize_paragraph_aligns(&mut self) {
        if self.paragraph_aligns.is_empty() {
            self.paragraph_aligns.push((0, TextAlign::Left));
            return;
        }
        self.paragraph_aligns.sort_by_key(|&(st, _)| st);
        self.paragraph_aligns.dedup_by_key(|(st, _)| *st);
        if self.paragraph_aligns[0].0 != 0 {
            self.paragraph_aligns.insert(0, (0, TextAlign::Left));
        }
    }

    pub fn set_alignment_for_range(&mut self, start: usize, end: usize, align: TextAlign) {
        let s = self.clamp_to_boundary(start.min(end));
        let e = self.clamp_to_boundary(start.max(end));

        let p_start = self.find_paragraph_start(s);
        let p_end = self.find_paragraph_end(e);
        let after_p_end = p_end + 1;
        let trailing_align = if after_p_end <= self.text.len() {
            Some(self.alignment_at_offset(after_p_end))
        } else {
            None
        };

        let mut offset = p_start;
        while offset <= p_end && offset <= self.text.len() {
            if let Some(entry) = self
                .paragraph_aligns
                .iter_mut()
                .find(|(st, _)| *st == offset)
            {
                entry.1 = align;
            } else {
                self.paragraph_aligns.push((offset, align));
            }
            offset = self.find_paragraph_end(offset) + 1;
        }

        if let Some(t_align) = trailing_align {
            if !self.paragraph_aligns.iter().any(|(st, _)| *st == after_p_end) {
                self.paragraph_aligns.push((after_p_end, t_align));
            }
        }

        self.normalize_paragraph_aligns();
    }

    pub fn find_paragraph_start(&self, offset: usize) -> usize {
        let safe = self.clamp_to_boundary(offset);
        if safe == 0 {
            return 0;
        }
        match self.text[..safe].rfind('\n') {
            Some(nl) => nl + 1,
            None => 0,
        }
    }

    pub fn find_paragraph_end(&self, offset: usize) -> usize {
        let safe = self.clamp_to_boundary(offset);
        match self.text[safe..].find('\n') {
            Some(nl) => safe + nl,
            None => self.text.len(),
        }
    }

    pub fn extract_slice(&self, start: usize, end: usize) -> AttributedBuffer {
        let s = self.clamp_to_boundary(start.min(end));
        let e = self.clamp_to_boundary(start.max(end));
        if s >= e {
            return AttributedBuffer::new();
        }

        let sub_text = self.text[s..e].to_string();
        let mut sub_runs = Vec::new();

        for run in &self.runs {
            if run.end <= s || run.start >= e {
                continue;
            }
            let r_start = run.start.max(s) - s;
            let r_end = run.end.min(e) - s;
            if r_start < r_end {
                let mut r = run.clone();
                r.start = r_start;
                r.end = r_end;
                sub_runs.push(r);
            }
        }

        let mut sub_aligns = vec![(0, self.alignment_at_offset(s))];
        for &(st, al) in &self.paragraph_aligns {
            if st > s && st < e {
                sub_aligns.push((st - s, al));
            }
        }

        let mut out = AttributedBuffer {
            text: sub_text,
            runs: sub_runs,
            paragraph_aligns: sub_aligns,
        };
        out.normalize_paragraph_aligns();
        out
    }

    pub fn insert_attributed_buffer(&mut self, offset: usize, incoming: &AttributedBuffer) -> usize {
        if incoming.text.is_empty() {
            return offset;
        }
        let safe_off = self.clamp_to_boundary(offset);
        let inc_len = incoming.text.len();
        let trailing_align = self.alignment_at_offset(safe_off);
        let at_para_start = safe_off == 0 || self.text.as_bytes()[safe_off - 1] == b'\n';

        self.text.insert_str(safe_off, &incoming.text);

        for (st, _) in &mut self.paragraph_aligns {
            if *st > safe_off {
                *st += inc_len;
            }
        }

        let has_newlines = incoming.text.contains('\n');
        for &(st, al) in &incoming.paragraph_aligns {
            if st == 0 {
                if at_para_start {
                    if let Some(entry) = self
                        .paragraph_aligns
                        .iter_mut()
                        .find(|(p, _)| *p == safe_off)
                    {
                        entry.1 = al;
                    } else {
                        self.paragraph_aligns.push((safe_off, al));
                    }
                }
            } else {
                self.paragraph_aligns.push((safe_off + st, al));
            }
        }

        if has_newlines {
            let after_inc = safe_off + inc_len;
            if after_inc <= self.text.len()
                && !self.paragraph_aligns.iter().any(|(p, _)| *p == after_inc)
            {
                let last_inc_align = incoming
                    .paragraph_aligns
                    .last()
                    .map(|x| x.1)
                    .unwrap_or(trailing_align);
                if last_inc_align != trailing_align {
                    self.paragraph_aligns.push((after_inc, trailing_align));
                }
            }
        }
        self.normalize_paragraph_aligns();

        for run in &mut self.runs {
            if run.start >= safe_off {
                run.start += inc_len;
                run.end += inc_len;
            } else if run.end > safe_off {
                run.end += inc_len;
            }
        }

        for inc_run in &incoming.runs {
            let mut shifted = inc_run.clone();
            shifted.start += safe_off;
            shifted.end += safe_off;
            self.runs.push(shifted);
        }

        self.normalize_runs();
        safe_off + inc_len
    }

    pub fn normalize_runs(&mut self) {
        if self.runs.is_empty() {
            return;
        }
        self.runs.retain(|r| r.start < r.end);
        self.runs.sort_by_key(|r| r.start);

        let mut merged: Vec<TextRun> = Vec::with_capacity(self.runs.len());
        for run in self.runs.drain(..) {
            if let Some(last) = merged.last_mut() {
                if last.end == run.start
                    && last.matches_style(
                        run.font_family,
                        run.size_pt,
                        run.color,
                        run.is_bold,
                        run.is_italic,
                    )
                {
                    last.end = run.end;
                    continue;
                }
            }
            merged.push(run);
        }
        self.runs = merged;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn insert_char(
        &mut self,
        offset: usize,
        ch: char,
        active_font: FontFamily,
        active_size: f32,
        active_color: u32,
        active_bold: bool,
        active_italic: bool,
    ) -> usize {
        let safe_off = self.clamp_to_boundary(offset);
        let ch_len = ch.len_utf8();
        let align_before = self.alignment_at_offset(safe_off);
        self.text.insert(safe_off, ch);

        for (st, _) in &mut self.paragraph_aligns {
            if *st > safe_off {
                *st += ch_len;
            }
        }
        if ch == '\n' {
            self.paragraph_aligns.push((safe_off + 1, align_before));
            self.normalize_paragraph_aligns();
        }

        if self.runs.is_empty() {
            self.runs.push(TextRun {
                start: 0,
                end: ch_len,
                font_family: active_font,
                size_pt: active_size,
                color: active_color,
                is_bold: active_bold,
                is_italic: active_italic,
            });
            return safe_off + ch_len;
        }

        let mut new_runs = Vec::with_capacity(self.runs.len() + 2);
        let mut handled = false;

        for run in self.runs.drain(..) {
            if run.end < safe_off {
                new_runs.push(run);
            } else if run.start > safe_off {
                let mut shifted = run;
                shifted.start += ch_len;
                shifted.end += ch_len;
                new_runs.push(shifted);
            } else if run.matches_style(
                active_font,
                active_size,
                active_color,
                active_bold,
                active_italic,
            ) {
                let mut expanded = run;
                expanded.end += ch_len;
                new_runs.push(expanded);
                handled = true;
            } else if safe_off == run.start {
                if !handled {
                    new_runs.push(TextRun {
                        start: safe_off,
                        end: safe_off + ch_len,
                        font_family: active_font,
                        size_pt: active_size,
                        color: active_color,
                        is_bold: active_bold,
                        is_italic: active_italic,
                    });
                    handled = true;
                }
                let mut shifted = run;
                shifted.start += ch_len;
                shifted.end += ch_len;
                new_runs.push(shifted);
            } else if safe_off == run.end {
                new_runs.push(run);
                if !handled {
                    new_runs.push(TextRun {
                        start: safe_off,
                        end: safe_off + ch_len,
                        font_family: active_font,
                        size_pt: active_size,
                        color: active_color,
                        is_bold: active_bold,
                        is_italic: active_italic,
                    });
                    handled = true;
                }
            } else {
                new_runs.push(TextRun {
                    start: run.start,
                    end: safe_off,
                    font_family: run.font_family,
                    size_pt: run.size_pt,
                    color: run.color,
                    is_bold: run.is_bold,
                    is_italic: run.is_italic,
                });
                new_runs.push(TextRun {
                    start: safe_off,
                    end: safe_off + ch_len,
                    font_family: active_font,
                    size_pt: active_size,
                    color: active_color,
                    is_bold: active_bold,
                    is_italic: active_italic,
                });
                handled = true;
                new_runs.push(TextRun {
                    start: safe_off + ch_len,
                    end: run.end + ch_len,
                    font_family: run.font_family,
                    size_pt: run.size_pt,
                    color: run.color,
                    is_bold: run.is_bold,
                    is_italic: run.is_italic,
                });
            }
        }

        if !handled {
            new_runs.push(TextRun {
                start: safe_off,
                end: safe_off + ch_len,
                font_family: active_font,
                size_pt: active_size,
                color: active_color,
                is_bold: active_bold,
                is_italic: active_italic,
            });
        }

        self.runs = new_runs;
        self.normalize_runs();
        safe_off + ch_len
    }

    pub fn delete_range(&mut self, start: usize, end: usize) -> usize {
        let s = self.clamp_to_boundary(start.min(end));
        let e = self.clamp_to_boundary(start.max(end));
        if s >= e {
            return s;
        }

        let removed = e - s;
        let start_align = self.alignment_at_offset(s);
        let s_is_para_start = s == 0 || self.text.as_bytes()[s - 1] == b'\n';

        self.text.drain(s..e);

        for run in &mut self.runs {
            run.start = if run.start <= s {
                run.start
            } else if run.start <= e {
                s
            } else {
                run.start - removed
            };
            run.end = if run.end <= s {
                run.end
            } else if run.end <= e {
                s
            } else {
                run.end - removed
            };
        }
        self.normalize_runs();

        let mut updated_aligns = Vec::with_capacity(self.paragraph_aligns.len());
        for &(st, al) in &self.paragraph_aligns {
            if st < s {
                updated_aligns.push((st, al));
            } else if st >= e {
                updated_aligns.push((st - removed, al));
            }
        }
        if s_is_para_start && !updated_aligns.iter().any(|(st, _)| *st == s) {
            updated_aligns.push((s, start_align));
        }
        self.paragraph_aligns = updated_aligns;
        self.normalize_paragraph_aligns();

        s
    }

    pub fn delete_backwards(&mut self, offset: usize) -> usize {
        let safe_off = self.clamp_to_boundary(offset);
        if safe_off == 0 || self.text.is_empty() {
            return 0;
        }
        let prev_off = self.prev_char_boundary(safe_off);
        self.delete_range(prev_off, safe_off)
    }

    pub fn delete_forwards(&mut self, offset: usize) -> usize {
        let safe_off = self.clamp_to_boundary(offset);
        if safe_off >= self.text.len() {
            return safe_off;
        }
        let next_off = self.next_char_boundary(safe_off);
        self.delete_range(safe_off, next_off)
    }

    pub fn apply_color_range(&mut self, start: usize, end: usize, color: u32) {
        let s = self.clamp_to_boundary(start.min(end));
        let e = self.clamp_to_boundary(start.max(end));
        if s >= e {
            return;
        }
        let mut new_runs = Vec::new();
        for run in &self.runs {
            if run.end <= s || run.start >= e {
                new_runs.push(run.clone());
            } else {
                if run.start < s {
                    let mut pre = run.clone();
                    pre.end = s;
                    new_runs.push(pre);
                }
                let mut mid = run.clone();
                mid.start = run.start.max(s);
                mid.end = run.end.min(e);
                mid.color = color;
                new_runs.push(mid);
                if run.end > e {
                    let mut post = run.clone();
                    post.start = e;
                    new_runs.push(post);
                }
            }
        }
        self.runs = new_runs;
        self.normalize_runs();
    }

    pub fn apply_font_range(&mut self, start: usize, end: usize, font_family: FontFamily) {
        let s = self.clamp_to_boundary(start.min(end));
        let e = self.clamp_to_boundary(start.max(end));
        if s >= e {
            return;
        }
        let mut new_runs = Vec::new();
        for run in &self.runs {
            if run.end <= s || run.start >= e {
                new_runs.push(run.clone());
            } else {
                if run.start < s {
                    let mut pre = run.clone();
                    pre.end = s;
                    new_runs.push(pre);
                }
                let mut mid = run.clone();
                mid.start = run.start.max(s);
                mid.end = run.end.min(e);
                mid.font_family = font_family;
                new_runs.push(mid);
                if run.end > e {
                    let mut post = run.clone();
                    post.start = e;
                    new_runs.push(post);
                }
            }
        }
        self.runs = new_runs;
        self.normalize_runs();
    }

    pub fn apply_size_range(&mut self, start: usize, end: usize, size_pt: f32) {
        let s = self.clamp_to_boundary(start.min(end));
        let e = self.clamp_to_boundary(start.max(end));
        if s >= e {
            return;
        }
        let mut new_runs = Vec::new();
        for run in &self.runs {
            if run.end <= s || run.start >= e {
                new_runs.push(run.clone());
            } else {
                if run.start < s {
                    let mut pre = run.clone();
                    pre.end = s;
                    new_runs.push(pre);
                }
                let mut mid = run.clone();
                mid.start = run.start.max(s);
                mid.end = run.end.min(e);
                mid.size_pt = size_pt;
                new_runs.push(mid);
                if run.end > e {
                    let mut post = run.clone();
                    post.start = e;
                    new_runs.push(post);
                }
            }
        }
        self.runs = new_runs;
        self.normalize_runs();
    }

    pub fn apply_bold_range(&mut self, start: usize, end: usize, is_bold: bool) {
        let s = self.clamp_to_boundary(start.min(end));
        let e = self.clamp_to_boundary(start.max(end));
        if s >= e {
            return;
        }
        let mut new_runs = Vec::new();
        for run in &self.runs {
            if run.end <= s || run.start >= e {
                new_runs.push(run.clone());
            } else {
                if run.start < s {
                    let mut pre = run.clone();
                    pre.end = s;
                    new_runs.push(pre);
                }
                let mut mid = run.clone();
                mid.start = run.start.max(s);
                mid.end = run.end.min(e);
                mid.is_bold = is_bold;
                new_runs.push(mid);
                if run.end > e {
                    let mut post = run.clone();
                    post.start = e;
                    new_runs.push(post);
                }
            }
        }
        self.runs = new_runs;
        self.normalize_runs();
    }

    pub fn apply_italic_range(&mut self, start: usize, end: usize, is_italic: bool) {
        let s = self.clamp_to_boundary(start.min(end));
        let e = self.clamp_to_boundary(start.max(end));
        if s >= e {
            return;
        }
        let mut new_runs = Vec::new();
        for run in &self.runs {
            if run.end <= s || run.start >= e {
                new_runs.push(run.clone());
            } else {
                if run.start < s {
                    let mut pre = run.clone();
                    pre.end = s;
                    new_runs.push(pre);
                }
                let mut mid = run.clone();
                mid.start = run.start.max(s);
                mid.end = run.end.min(e);
                mid.is_italic = is_italic;
                new_runs.push(mid);
                if run.end > e {
                    let mut post = run.clone();
                    post.start = e;
                    new_runs.push(post);
                }
            }
        }
        self.runs = new_runs;
        self.normalize_runs();
    }

    #[inline(always)]
    pub fn clamp_to_boundary(&self, offset: usize) -> usize {
        let len = self.text.len();
        if offset >= len {
            return len;
        }
        let mut idx = offset;
        while idx > 0 && !self.text.is_char_boundary(idx) {
            idx -= 1;
        }
        idx
    }

    #[inline(always)]
    pub fn prev_char_boundary(&self, offset: usize) -> usize {
        if offset == 0 {
            return 0;
        }
        let mut idx = offset - 1;
        while idx > 0 && !self.text.is_char_boundary(idx) {
            idx -= 1;
        }
        idx
    }

    #[inline(always)]
    pub fn next_char_boundary(&self, offset: usize) -> usize {
        let len = self.text.len();
        if offset >= len {
            return len;
        }
        let mut idx = offset + 1;
        while idx < len && !self.text.is_char_boundary(idx) {
            idx += 1;
        }
        idx
    }
}

// =========================================================================
// LAYOUT GLYPHS & FORMATTED LINES
// =========================================================================

#[derive(Clone)]
pub struct LayoutGlyph {
    pub byte_offset: usize,
    pub ch: char,
    pub font_family: FontFamily,
    pub size_pt: f32,
    pub color: u32,
    pub is_bold: bool,
    pub is_italic: bool,
    pub advance: f32,
    pub rendered_x: f32,
}

#[derive(Clone)]
pub struct LayoutWord {
    pub glyphs: Vec<LayoutGlyph>,
    pub raw_width: f32,
    pub max_size_pt: f32,
    pub is_whitespace: bool,
    pub is_newline: bool,
    pub is_monospace: bool,
}

#[derive(Clone)]
pub struct FormattedLine {
    pub words: Vec<LayoutWord>,
    pub page_index: usize,
    pub start_x: f32,
    pub y_baseline: f32,
    pub line_height: f32,
    pub target_width: f32,
    pub is_terminal: bool,
    pub byte_start: usize,
    pub byte_end: usize,
    pub alignment: TextAlign,
}

// =========================================================================
// RICH TEXT TYPOGRAPHIC & ILLUMINATION ENGINE
// =========================================================================

pub struct RichTextEngine {
    pub doc: AttributedBuffer,
    pub cursor_pos: usize,
    pub selection_anchor: Option<usize>,
    pub caret_timer: Instant,

    pub plates: Vec<EmbeddedPlate>,
    pub selected_plate_id: Option<u64>,
    pub resizing_handle: Option<usize>,
    pub is_moving_plate: bool,
    pub drag_start_mouse: (isize, isize),
    pub drag_start_plate_geo: (f32, f32, f32, f32),

    pub active_font: FontFamily,
    pub active_size: f32,
    pub active_color: u32,
    pub active_bold: bool,
    pub active_italic: bool,
    pub active_list_kind: ListKind,

    pub cached_lines: Vec<FormattedLine>,
    pub is_dirty: bool,
    pub cached_content_w: f32,
    pub cached_content_h: f32,
    pub total_pages: usize,

    pub glyph_cache: GlyphCache,
    plate_mip_cache: HashMap<u64, CachedPlateMip>,
}

impl Default for RichTextEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl RichTextEngine {
    pub fn new() -> Self {
        Self {
            doc: AttributedBuffer::new(),
            cursor_pos: 0,
            selection_anchor: None,
            caret_timer: Instant::now(),

            plates: Vec::new(),
            selected_plate_id: None,
            resizing_handle: None,
            is_moving_plate: false,
            drag_start_mouse: (0, 0),
            drag_start_plate_geo: (0.0, 0.0, 0.0, 0.0),

            active_font: FontFamily::Spectral,
            active_size: 16.0,
            active_color: INKS_DAY[0],
            active_bold: false,
            active_italic: false,
            active_list_kind: ListKind::None,

            cached_lines: Vec::new(),
            is_dirty: true,
            cached_content_w: 0.0,
            cached_content_h: 0.0,
            total_pages: 1,

            glyph_cache: GlyphCache::new(),
            plate_mip_cache: HashMap::new(),
        }
    }

    /// Returns the active page index based on cursor visibility or viewport scroll position.
    pub fn active_page_index(&self, paper: &PaperGeometry, scroll_y: f32) -> usize {
        let page_stride = (paper.h + paper.page_gap_px()).max(1) as f32;
        let viewport_page = ((scroll_y + paper.h as f32 * 0.35) / page_stride)
            .floor()
            .max(0.0) as usize;

        let cursor_page = self
            .cached_lines
            .iter()
            .rfind(|l| self.cursor_pos >= l.byte_start && self.cursor_pos <= l.byte_end)
            .map(|l| l.page_index);

        let chosen = match cursor_page {
            Some(cp) => {
                let page_top = cp as f32 * page_stride;
                let page_bot = page_top + paper.h as f32;
                let view_top = scroll_y;
                let view_bot = scroll_y + paper.h as f32;
                if page_bot >= view_top && page_top <= view_bot {
                    cp
                } else {
                    viewport_page
                }
            }
            None => viewport_page,
        };

        chosen.min(self.total_pages.saturating_sub(1))
    }

    pub fn selected_plate_align(&self) -> Option<TextAlign> {
        let id = self.selected_plate_id?;
        let plate = self.plates.iter().find(|p| p.id == id)?;
        Some(match plate.wrap {
            ImageWrapMode::FloatLeft => TextAlign::Left,
            ImageWrapMode::FloatRight => TextAlign::Right,
            ImageWrapMode::BlockCenter => TextAlign::Center,
        })
    }

    /// Aligns the currently selected plate (`[L]` / `[C]` / `[R]` / `[J]`) inside content margins.
    pub fn align_selected_plate(&mut self, align: TextAlign, paper: &PaperGeometry) -> bool {
        let Some(plate_id) = self.selected_plate_id else {
            return false;
        };
        let Some(plate) = self.plates.iter_mut().find(|p| p.id == plate_id) else {
            return false;
        };

        let content_w = paper.w.saturating_sub(paper.margin_left + paper.margin_right) as f32;
        match align {
            TextAlign::Left => {
                plate.wrap = ImageWrapMode::FloatLeft;
                plate.rel_x = 0.0;
            }
            TextAlign::Center | TextAlign::Justify => {
                plate.wrap = ImageWrapMode::BlockCenter;
                plate.rel_x = (content_w - plate.width) * 0.5;
            }
            TextAlign::Right => {
                plate.wrap = ImageWrapMode::FloatRight;
                plate.rel_x = content_w - plate.width;
            }
        }
        self.is_dirty = true;
        true
    }

    pub fn hit_test_active_plate_chrome(
        &self,
        mx: isize,
        my: isize,
        paper: &PaperGeometry,
        scroll_y: f32,
    ) -> bool {
        let Some(plate_id) = self.selected_plate_id else {
            return false;
        };
        let Some(plate) = self.plates.iter().find(|p| p.id == plate_id) else {
            return false;
        };
        Self::hit_test_plate_handles(plate, paper, scroll_y, mx, my).is_some()
            || Self::hit_test_move_grip(plate, paper, scroll_y, mx, my)
    }

    pub fn insert_char(&mut self, ch: char) {
        if let Some((s, e)) = self.selection_bounds() {
            self.delete_selection_range(s, e);
        }

        self.selected_plate_id = None;
        self.resizing_handle = None;
        self.is_moving_plate = false;

        if ch == '\n' {
            if self.active_list_kind != ListKind::None {
                let p_start = self.doc.find_paragraph_start(self.cursor_pos);
                let safe_cur = self.doc.clamp_to_boundary(self.cursor_pos);
                let current_line = &self.doc.text[p_start..safe_cur];

                let is_empty_bullet = current_line == "• " || current_line == "•";
                let is_empty_numbered = current_line
                    .chars()
                    .all(|c| c.is_ascii_digit() || c == '.' || c == ' ')
                    && current_line.contains('.');

                if is_empty_bullet || is_empty_numbered {
                    self.cursor_pos = self.doc.delete_range(p_start, safe_cur);
                    self.active_list_kind = ListKind::None;
                    self.selection_anchor = None;
                    self.caret_timer = Instant::now();
                    self.is_dirty = true;
                    return;
                }
            }

            self.cursor_pos = self.doc.insert_char(
                self.cursor_pos,
                '\n',
                self.active_font,
                self.active_size,
                self.active_color,
                self.active_bold,
                self.active_italic,
            );

            match self.active_list_kind {
                ListKind::Bullet => {
                    self.insert_str("• ");
                }
                ListKind::Numbered(n) => {
                    let next_n = n + 1;
                    self.active_list_kind = ListKind::Numbered(next_n);
                    let prefix = format!("{}. ", next_n);
                    self.insert_str(&prefix);
                }
                ListKind::None => {}
            }
        } else {
            self.cursor_pos = self.doc.insert_char(
                self.cursor_pos,
                ch,
                self.active_font,
                self.active_size,
                self.active_color,
                self.active_bold,
                self.active_italic,
            );
        }

        self.selection_anchor = None;
        self.caret_timer = Instant::now();
        self.is_dirty = true;
    }

    pub fn insert_str(&mut self, content: &str) {
        if content.is_empty() {
            return;
        }
        if let Some((s, e)) = self.selection_bounds() {
            self.delete_selection_range(s, e);
        }
        self.selected_plate_id = None;
        for ch in content.chars() {
            self.cursor_pos = self.doc.insert_char(
                self.cursor_pos,
                ch,
                self.active_font,
                self.active_size,
                self.active_color,
                self.active_bold,
                self.active_italic,
            );
        }
        self.selection_anchor = None;
        self.caret_timer = Instant::now();
        self.is_dirty = true;
    }

    pub fn set_alignment(&mut self, align: TextAlign) {
        if let Some((s, e)) = self.selection_bounds() {
            self.doc.set_alignment_for_range(s, e, align);
        } else {
            self.doc
                .set_alignment_for_range(self.cursor_pos, self.cursor_pos, align);
        }
        self.is_dirty = true;
    }

    pub fn insert_latex_macro(&mut self, sym: MathSymbol) {
        let macro_text = match sym {
            MathSymbol::Fraction => "\\frac{a}{b}",
            MathSymbol::SquareRoot => "\\sqrt{x}",
            MathSymbol::Integral => "∫",
            MathSymbol::Summation => "∑",
            MathSymbol::PartialDiff => "∂",
            MathSymbol::Alpha => "α",
            MathSymbol::Beta => "β",
            MathSymbol::Pi => "π",
            MathSymbol::Infinity => "∞",
        };
        self.insert_str(macro_text);
    }

    pub fn selected_text(&self) -> Option<String> {
        let (s, e) = self.selection_bounds()?;
        let safe_s = self.doc.clamp_to_boundary(s);
        let safe_e = self.doc.clamp_to_boundary(e);
        if safe_s < safe_e && safe_e <= self.doc.text.len() {
            Some(self.doc.text[safe_s..safe_e].to_string())
        } else {
            None
        }
    }

    pub fn delete_backwards(&mut self) {
        if let Some((s, e)) = self.selection_bounds() {
            self.delete_selection_range(s, e);
        } else {
            self.cursor_pos = self.doc.delete_backwards(self.cursor_pos);
        }
        self.selection_anchor = None;
        self.caret_timer = Instant::now();
        self.is_dirty = true;
    }

    pub fn delete_forwards(&mut self) {
        if let Some((s, e)) = self.selection_bounds() {
            self.delete_selection_range(s, e);
        } else {
            self.cursor_pos = self.doc.delete_forwards(self.cursor_pos);
        }
        self.selection_anchor = None;
        self.caret_timer = Instant::now();
        self.is_dirty = true;
    }

    pub fn selection_bounds(&self) -> Option<(usize, usize)> {
        if let Some(anchor) = self.selection_anchor {
            if anchor != self.cursor_pos {
                return Some((anchor.min(self.cursor_pos), anchor.max(self.cursor_pos)));
            }
        }
        None
    }

    pub fn delete_selection_range(&mut self, start: usize, end: usize) {
        self.cursor_pos = self.doc.delete_range(start, end);
        self.selection_anchor = None;
        self.is_dirty = true;
    }

    pub fn apply_color_to_selection(&mut self, color: u32) {
        if let Some((s, e)) = self.selection_bounds() {
            self.doc.apply_color_range(s, e, color);
            self.is_dirty = true;
        }
    }

    pub fn apply_font_to_selection(&mut self, font_family: FontFamily) {
        if let Some((s, e)) = self.selection_bounds() {
            self.doc.apply_font_range(s, e, font_family);
            self.is_dirty = true;
        }
    }

    pub fn apply_size_to_selection(&mut self, size_pt: f32) {
        if let Some((s, e)) = self.selection_bounds() {
            self.doc.apply_size_range(s, e, size_pt);
            self.is_dirty = true;
        }
    }

    pub fn apply_bold_to_selection(&mut self, is_bold: bool) {
        if let Some((s, e)) = self.selection_bounds() {
            self.doc.apply_bold_range(s, e, is_bold);
            self.is_dirty = true;
        }
    }

    pub fn apply_italic_to_selection(&mut self, is_italic: bool) {
        if let Some((s, e)) = self.selection_bounds() {
            self.doc.apply_italic_range(s, e, is_italic);
            self.is_dirty = true;
        }
    }

    pub fn select_all(&mut self) {
        self.selection_anchor = Some(0);
        self.cursor_pos = self.doc.text.len();
    }

    pub fn clear_selection(&mut self) {
        self.selection_anchor = None;
        self.selected_plate_id = None;
        self.resizing_handle = None;
        self.is_moving_plate = false;
    }

    pub fn hit_test_offset(&self, mx: isize, my: isize, scroll_y: f32) -> usize {
        if self.doc.text.is_empty() || self.cached_lines.is_empty() {
            return 0;
        }
        let fx = mx as f32;
        let fy = my as f32 + scroll_y;

        let mut best_line: Option<&FormattedLine> = None;
        let mut min_line_dist = f32::MAX;

        for line in &self.cached_lines {
            let line_top = line.y_baseline - line.line_height;
            let line_bottom = line.y_baseline + (line.line_height * 0.3);

            if fy >= line_top && fy <= line_bottom {
                best_line = Some(line);
                break;
            }
            let dist = (fy - line.y_baseline).abs();
            if dist < min_line_dist {
                min_line_dist = dist;
                best_line = Some(line);
            }
        }

        let line = match best_line {
            Some(l) => l,
            None => return self.doc.text.len(),
        };

        if line.words.is_empty() || fx <= line.start_x {
            return line.byte_start;
        }

        let mut closest_offset = line.byte_start;
        let mut min_x_dist = f32::MAX;

        for word in &line.words {
            for g in &word.glyphs {
                let mid_x = g.rendered_x + (g.advance * 0.5);
                let dist = (fx - mid_x).abs();
                if dist < min_x_dist {
                    min_x_dist = dist;
                    closest_offset = if fx >= mid_x {
                        g.byte_offset + g.ch.len_utf8()
                    } else {
                        g.byte_offset
                    };
                }
            }
        }
        self.doc.clamp_to_boundary(closest_offset)
    }

    pub fn plate_screen_rect(
        plate: &EmbeddedPlate,
        paper: &PaperGeometry,
        scroll_y: f32,
    ) -> (isize, isize, usize, usize) {
        let page_gap = paper.page_gap_px() as f32;
        let content_x = (paper.x + paper.margin_left as isize) as f32;
        let content_y = (paper.y + paper.margin_top as isize) as f32;

        let base_page_y = content_y + (plate.page_index as f32 * (paper.h as f32 + page_gap));
        let dy = (base_page_y + plate.rel_y - scroll_y).round() as isize;
        let dx = (content_x + plate.rel_x).round() as isize;
        let pw = plate.width.round().max(0.0) as usize;
        let ph = plate.height.round().max(0.0) as usize;

        (dx, dy, pw, ph)
    }

    pub fn screen_to_plate_canvas(
        plate: &EmbeddedPlate,
        paper: &PaperGeometry,
        scroll_y: f32,
        mx: isize,
        my: isize,
    ) -> Option<(isize, isize)> {
        let (dx, dy, pw, ph) = Self::plate_screen_rect(plate, paper, scroll_y);
        let rel_x = mx - dx;
        let rel_y = my - dy;

        if rel_x >= 0 && (rel_x as usize) < pw && rel_y >= 0 && (rel_y as usize) < ph {
            if plate.img_w == 0 || plate.img_h == 0 || pw == 0 || ph == 0 {
                return None;
            }
            let cx = ((rel_x as f32 / pw as f32) * plate.img_w as f32).floor() as isize;
            let cy = ((rel_y as f32 / ph as f32) * plate.img_h as f32).floor() as isize;

            let u_cx = (cx.max(0) as usize).min(plate.img_w.saturating_sub(1));
            let u_cy = (cy.max(0) as usize).min(plate.img_h.saturating_sub(1));
            let idx = u_cy * plate.img_w + u_cx;

            if idx < plate.pixels.len() {
                let alpha = (plate.pixels[idx] >> 24) & 0xFF;
                if alpha <= 10 {
                    return None;
                }
            }

            Some((cx, cy))
        } else {
            None
        }
    }

    pub fn hit_test_plate_handles(
        plate: &EmbeddedPlate,
        paper: &PaperGeometry,
        scroll_y: f32,
        mx: isize,
        my: isize,
    ) -> Option<usize> {
        let (dx, dy, pw_u, ph_u) = Self::plate_screen_rect(plate, paper, scroll_y);
        let pw = pw_u as isize;
        let ph = ph_u as isize;

        let handles = [
            (dx, dy),
            (dx + pw / 2, dy),
            (dx + pw, dy),
            (dx + pw, dy + ph / 2),
            (dx + pw, dy + ph),
            (dx + pw / 2, dy + ph),
            (dx, dy + ph),
            (dx, dy + ph / 2),
        ];

        for (idx, (hx, hy)) in handles.iter().enumerate() {
            if (mx - hx).abs() <= 10 && (my - hy).abs() <= 10 {
                return Some(idx);
            }
        }
        None
    }

    pub fn hit_test_move_grip(
        plate: &EmbeddedPlate,
        paper: &PaperGeometry,
        scroll_y: f32,
        mx: isize,
        my: isize,
    ) -> bool {
        let (dx, dy, pw_u, _) = Self::plate_screen_rect(plate, paper, scroll_y);
        let pw = pw_u as isize;
        let grip_y = dy - 16;

        mx >= dx && mx <= dx + pw && my >= grip_y && my < dy
    }

    pub fn handle_mouse_down_text(
        &mut self,
        mx: isize,
        my: isize,
        paper: &PaperGeometry,
        scroll_y: f32,
    ) {
        if let Some(plate_id) = self.selected_plate_id {
            if let Some(plate) = self.plates.iter().find(|p| p.id == plate_id) {
                if let Some(handle_idx) = Self::hit_test_plate_handles(plate, paper, scroll_y, mx, my)
                {
                    self.resizing_handle = Some(handle_idx);
                    self.is_moving_plate = false;
                    self.drag_start_mouse = (mx, my);
                    self.drag_start_plate_geo =
                        (plate.rel_x, plate.rel_y, plate.width, plate.height);
                    return;
                }

                if Self::hit_test_move_grip(plate, paper, scroll_y, mx, my) {
                    self.is_moving_plate = true;
                    self.resizing_handle = None;
                    self.drag_start_mouse = (mx, my);
                    self.drag_start_plate_geo =
                        (plate.rel_x, plate.rel_y, plate.width, plate.height);
                    return;
                }
            }
        }

        let mut hit_plate_idx = None;
        for (idx, plate) in self.plates.iter().enumerate().rev() {
            if Self::screen_to_plate_canvas(plate, paper, scroll_y, mx, my).is_some() {
                hit_plate_idx = Some(idx);
                break;
            }
        }

        if let Some(idx) = hit_plate_idx {
            let plate = &self.plates[idx];
            self.selected_plate_id = Some(plate.id);
            self.is_moving_plate = true;
            self.drag_start_mouse = (mx, my);
            self.drag_start_plate_geo = (plate.rel_x, plate.rel_y, plate.width, plate.height);
            self.is_dirty = true;
            return;
        }

        self.selected_plate_id = None;
        self.is_moving_plate = false;
        let offset = self.hit_test_offset(mx, my, scroll_y);
        self.cursor_pos = offset;
        self.selection_anchor = Some(offset);
        self.caret_timer = Instant::now();
    }

    pub fn handle_mouse_drag_text(
        &mut self,
        mx: isize,
        my: isize,
        paper: &PaperGeometry,
        scroll_y: f32,
    ) {
        let content_w = paper.w.saturating_sub(paper.margin_left + paper.margin_right) as f32;
        let content_h = paper.h.saturating_sub(paper.margin_top + paper.margin_bottom) as f32;

        // 3mm bleed envelope of the A4 sheet (relative to content origin)
        let bleed_px = (3.0 * paper.px_per_mm()).round();
        let min_x = -(paper.margin_left as f32) + bleed_px;
        let max_right = content_w + (paper.margin_right as f32) - bleed_px;
        let min_y = -(paper.margin_top as f32) + bleed_px;
        let max_bottom = content_h + (paper.margin_bottom as f32) - bleed_px;
        let env_w = (max_right - min_x).max(60.0);
        let env_h = (max_bottom - min_y).max(60.0);

        if self.is_moving_plate {
            if let Some(plate_id) = self.selected_plate_id {
                if let Some(plate) = self.plates.iter_mut().find(|p| p.id == plate_id) {
                    let dmx = (mx - self.drag_start_mouse.0) as f32;
                    let dmy = (my - self.drag_start_mouse.1) as f32;
                    let (init_x, init_y, _, _) = self.drag_start_plate_geo;

                    let max_x = (max_right - plate.width).max(min_x);
                    let max_y = (max_bottom - plate.height).max(min_y);

                    plate.rel_x = (init_x + dmx).clamp(min_x, max_x);
                    plate.rel_y = (init_y + dmy).clamp(min_y, max_y);

                    self.is_dirty = true;
                    return;
                }
            }
        }

        if let Some(handle_idx) = self.resizing_handle {
            if let Some(plate_id) = self.selected_plate_id {
                if let Some(plate) = self.plates.iter_mut().find(|p| p.id == plate_id) {
                    let dmx = (mx - self.drag_start_mouse.0) as f32;
                    let dmy = (my - self.drag_start_mouse.1) as f32;
                    let (init_x, init_y, init_w, init_h) = self.drag_start_plate_geo;
                    let init_right = init_x + init_w;
                    let init_bottom = init_y + init_h;

                    let (mut new_x, mut new_y, mut new_w, mut new_h) = match handle_idx {
                        0 => (init_x + dmx, init_y + dmy, init_w - dmx, init_h - dmy),
                        1 => (init_x, init_y + dmy, init_w, init_h - dmy),
                        2 => (init_x, init_y + dmy, init_w + dmx, init_h - dmy),
                        3 => (init_x, init_y, init_w + dmx, init_h),
                        4 => (init_x, init_y, init_w + dmx, init_h + dmy),
                        5 => (init_x, init_y, init_w, init_h + dmy),
                        6 => (init_x + dmx, init_y, init_w - dmx, init_h + dmy),
                        7 => (init_x + dmx, init_y, init_w - dmx, init_h),
                        _ => (init_x, init_y, init_w, init_h),
                    };

                    new_w = new_w.clamp(60.0, env_w);
                    new_h = new_h.clamp(60.0, env_h);

                    if matches!(handle_idx, 0 | 6 | 7) {
                        new_x = (init_right - new_w).clamp(min_x, (max_right - new_w).max(min_x));
                        new_w = (init_right - new_x).clamp(60.0, env_w);
                    } else {
                        new_x = new_x.clamp(min_x, (max_right - new_w).max(min_x));
                        new_w = new_w.min((max_right - new_x).max(60.0));
                    }

                    if matches!(handle_idx, 0 | 1 | 2) {
                        new_y = (init_bottom - new_h).clamp(min_y, (max_bottom - new_h).max(min_y));
                        new_h = (init_bottom - new_y).clamp(60.0, env_h);
                    } else {
                        new_y = new_y.clamp(min_y, (max_bottom - new_h).max(min_y));
                        new_h = new_h.min((max_bottom - new_y).max(60.0));
                    }

                    plate.rel_x = new_x;
                    plate.rel_y = new_y;
                    plate.width = new_w;
                    plate.height = new_h;
                    self.is_dirty = true;
                    return;
                }
            }
        }

        let offset = self.hit_test_offset(mx, my, scroll_y);
        self.cursor_pos = offset;
    }

    pub fn handle_mouse_up_text(&mut self) {
        if let Some(anchor) = self.selection_anchor {
            if anchor == self.cursor_pos {
                self.selection_anchor = None;
            }
        }
        self.resizing_handle = None;
        self.is_moving_plate = false;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        fb: &mut [u32],
        fb_w: usize,
        fb_h: usize,
        paper: &PaperGeometry,
        fonts: &FontSet,
        scroll_y: f32,
        is_dark_mode: bool,
    ) {
        if fb_w < 100 || fb_h < 100 || paper.w == 0 || paper.h == 0 || fb.len() < fb_w * fb_h {
            return;
        }

        let content_x = (paper.x + paper.margin_left as isize) as f32;
        let content_y = (paper.y + paper.margin_top as isize) as f32;
        let content_w = paper.w.saturating_sub(paper.margin_left + paper.margin_right) as f32;
        let content_h = paper.h.saturating_sub(paper.margin_top + paper.margin_bottom) as f32;
        let page_gap = paper.page_gap_px() as f32;

        let geom_changed = (self.cached_content_w - content_w).abs() > 0.5
            || (self.cached_content_h - content_h).abs() > 0.5;

        if self.is_dirty || geom_changed || self.cached_lines.is_empty() {
            let words = self.build_words(fonts);
            let (lines, pages) = self.layout_paged_lines(
                &words,
                content_x,
                content_y,
                content_w,
                content_h,
                page_gap,
                paper.h as f32,
            );
            self.cached_lines = lines;
            self.total_pages = pages;
            self.cached_content_w = content_w;
            self.cached_content_h = content_h;
            self.is_dirty = false;
        }

        let clip_min_y = paper.y.max(0);
        let clip_max_y = (paper.y + paper.h as isize).min(fb_h as isize).max(clip_min_y);

        render_plates(
            &self.plates,
            &mut self.plate_mip_cache,
            self.selected_plate_id,
            fb,
            fb_w,
            fb_h,
            paper,
            scroll_y,
            clip_min_y,
            clip_max_y,
        );

        let mut caret_coord: Option<(f32, f32, f32)> = None;
        let sel = self.selection_bounds();
        let sel_wash_col = if is_dark_mode { 0x00264F78 } else { 0x00C5A059 };
        let active_cursor = self.cursor_pos;
        let glyph_cache = &mut self.glyph_cache;

        for line in &mut self.cached_lines {
            let line_screen_y = line.y_baseline - scroll_y;

            if (line_screen_y + line.line_height) < clip_min_y as f32
                || (line_screen_y - line.line_height) > clip_max_y as f32
            {
                if active_cursor >= line.byte_start && active_cursor <= line.byte_end {
                    caret_coord = Some((line.start_x, line_screen_y, line.line_height));
                }
                continue;
            }

            let mut num_stretch_gaps = 0usize;
            let mut total_words_w = 0.0f32;
            let mut total_printable = 0usize;
            let mut has_proportional_ink = false;

            for word in &line.words {
                total_words_w += word.raw_width;
                if word.is_whitespace {
                    if !word.is_monospace {
                        num_stretch_gaps += 1;
                    }
                } else if !word.is_newline {
                    total_printable += word.glyphs.len();
                    if !word.is_monospace {
                        has_proportional_ink = true;
                    }
                }
            }

            let (line_pen_x, extra_space_per_gap, micro_track) = match line.alignment {
                TextAlign::Left => (line.start_x, 0.0, 0.0),
                TextAlign::Center => {
                    let off = ((line.target_width - total_words_w) * 0.5).max(0.0);
                    (line.start_x + off, 0.0, 0.0)
                }
                TextAlign::Right => {
                    let off = (line.target_width - total_words_w).max(0.0);
                    (line.start_x + off, 0.0, 0.0)
                }
                TextAlign::Justify => {
                    if num_stretch_gaps > 0 && !line.is_terminal && has_proportional_ink {
                        let surplus_w = line.target_width - total_words_w;
                        if surplus_w > 0.0 {
                            let space_pool = surplus_w * 0.85;
                            let micro_pool = surplus_w * 0.15;
                            let sp = space_pool / (num_stretch_gaps as f32);
                            let mt =
                                (micro_pool / total_printable.max(1) as f32).clamp(-0.40, 0.40);
                            (line.start_x, sp, mt)
                        } else {
                            (line.start_x, 0.0, 0.0)
                        }
                    } else {
                        (line.start_x, 0.0, 0.0)
                    }
                }
            };

            let mut pen_x = line_pen_x;

            if line.words.is_empty()
                && active_cursor >= line.byte_start
                && active_cursor <= line.byte_end
            {
                caret_coord = Some((line.start_x, line_screen_y, line.line_height));
            }

            for word in line.words.iter_mut() {
                let word_is_mono = word.is_monospace;
                for g in &mut word.glyphs {
                    g.rendered_x = pen_x;
                    let is_selected =
                        sel.is_some_and(|(s, e)| g.byte_offset >= s && g.byte_offset < e);
                    let advance = if word.is_whitespace {
                        if word_is_mono {
                            g.advance
                        } else {
                            g.advance + extra_space_per_gap
                        }
                    } else if word_is_mono {
                        g.advance
                    } else {
                        g.advance + micro_track
                    };

                    if is_selected {
                        let sx0 = pen_x.floor() as isize;
                        let sy0 = ((line_screen_y - line.line_height * 0.8).round() as isize)
                            .max(clip_min_y);
                        let sy1 = ((line_screen_y + line.line_height * 0.2).round() as isize)
                            .min(clip_max_y);
                        if sy1 > sy0 {
                            fill_rect(
                                fb,
                                fb_w,
                                fb_h,
                                sx0,
                                sy0,
                                advance.ceil().max(1.0) as usize,
                                (sy1 - sy0) as usize,
                                sel_wash_col,
                            );
                        }
                    }

                    if g.byte_offset == active_cursor {
                        caret_coord = Some((pen_x, line_screen_y, line.line_height));
                    }

                    if !word.is_whitespace && !word.is_newline {
                        let (glyph_font, needs_bold, needs_slant) =
                            fonts.resolve(g.font_family, g.is_bold, g.is_italic);
                        let apply_slant = needs_slant
                            && !(g.font_family == FontFamily::NewCMMath && (g.ch as u32) >= 0x2190);
                        let draw_color = resolve_render_color(g.color, is_dark_mode);
                        let stem_darken = !is_dark_mode && GammaLut::is_dark_ink(draw_color);
                        blit_clipped_glyph_velvet(
                            fb,
                            fb_w,
                            glyph_cache,
                            glyph_font,
                            g,
                            pen_x,
                            line_screen_y,
                            draw_color,
                            clip_min_y,
                            clip_max_y,
                            needs_bold,
                            apply_slant,
                            stem_darken,
                        );
                    }

                    pen_x += advance;
                    let next_off = g.byte_offset + g.ch.len_utf8();
                    if active_cursor == next_off {
                        caret_coord = Some((pen_x, line_screen_y, line.line_height));
                    }
                }
            }
        }

        let base_step = self.active_size * 1.5;
        let (cx, cy, ch_height) = caret_coord.unwrap_or_else(|| {
            if let Some(last_line) = self.cached_lines.last() {
                (
                    last_line.start_x,
                    last_line.y_baseline - scroll_y,
                    last_line.line_height,
                )
            } else {
                let init_x = content_x;
                let mut init_y = content_y + base_step;
                for plate in &self.plates {
                    if plate.page_index == 0 {
                        let p_bottom = content_y + plate.rel_y + plate.height;
                        let corridor = content_w - plate.width - 14.0;
                        if (corridor < 120.0 || plate.wrap == ImageWrapMode::BlockCenter)
                            && init_y < p_bottom + base_step
                        {
                            init_y = p_bottom + base_step;
                        }
                    }
                }
                (init_x, init_y - scroll_y, base_step)
            }
        });

        let caret_blink = (self.caret_timer.elapsed().as_millis() / 500) % 2 == 0;
        let top_y = ((cy - ch_height * 0.75).round() as isize).max(clip_min_y);
        let bottom_y = ((cy + ch_height * 0.20).round() as isize).min(clip_max_y);

        if caret_blink && bottom_y > top_y {
            let caret_color = if is_dark_mode { 0x00DCDCAA } else { 0x001A1A1A };
            draw_hairline_v(
                fb,
                fb_w,
                fb_h,
                cx.round() as isize,
                top_y,
                bottom_y,
                caret_color,
            );
            draw_hairline_v(
                fb,
                fb_w,
                fb_h,
                cx.round() as isize + 1,
                top_y,
                bottom_y,
                caret_color,
            );
        }
    }

    fn build_words(&self, fonts: &FontSet) -> Vec<LayoutWord> {
        let mut words = Vec::new();
        let mut cur_glyphs: Vec<LayoutGlyph> = Vec::new();
        let mut cur_width = 0.0f32;
        let mut cur_max_pt = 0.0f32;
        let mut cur_word_mono = true;

        let runs = if self.doc.runs.is_empty() {
            vec![TextRun {
                start: 0,
                end: self.doc.text.len(),
                font_family: self.active_font,
                size_pt: self.active_size,
                color: self.active_color,
                is_bold: self.active_bold,
                is_italic: self.active_italic,
            }]
        } else {
            self.doc.runs.clone()
        };

        for run in &runs {
            let r_start = run.start.min(self.doc.text.len());
            let r_end = run.end.min(self.doc.text.len());
            if r_start >= r_end {
                continue;
            }
            let slice = &self.doc.text[r_start..r_end];
            let mut byte_off = r_start;

            for ch in slice.chars() {
                let ch_len = ch.len_utf8();

                if ch == '\n' {
                    if !cur_glyphs.is_empty() {
                        words.push(LayoutWord {
                            glyphs: cur_glyphs,
                            raw_width: cur_width,
                            max_size_pt: cur_max_pt,
                            is_whitespace: false,
                            is_newline: false,
                            is_monospace: cur_word_mono,
                        });
                        cur_glyphs = Vec::new();
                        cur_width = 0.0;
                        cur_max_pt = 0.0;
                        cur_word_mono = true;
                    }
                    words.push(LayoutWord {
                        glyphs: vec![LayoutGlyph {
                            byte_offset: byte_off,
                            ch: '\n',
                            font_family: run.font_family,
                            size_pt: run.size_pt,
                            color: run.color,
                            is_bold: run.is_bold,
                            is_italic: run.is_italic,
                            advance: 0.0,
                            rendered_x: 0.0,
                        }],
                        raw_width: 0.0,
                        max_size_pt: run.size_pt,
                        is_whitespace: false,
                        is_newline: true,
                        is_monospace: run.font_family.is_monospace(),
                    });
                    byte_off += ch_len;
                    continue;
                }

                if ch.is_whitespace() {
                    if !cur_glyphs.is_empty() {
                        words.push(LayoutWord {
                            glyphs: cur_glyphs,
                            raw_width: cur_width,
                            max_size_pt: cur_max_pt,
                            is_whitespace: false,
                            is_newline: false,
                            is_monospace: cur_word_mono,
                        });
                        cur_glyphs = Vec::new();
                        cur_width = 0.0;
                        cur_max_pt = 0.0;
                        cur_word_mono = true;
                    }
                    let (font, needs_bold, _) =
                        fonts.resolve(run.font_family, run.is_bold, run.is_italic);
                    let space_adv = font.metrics(' ', run.size_pt).advance_width
                        + if needs_bold {
                            synth_bold_px(run.size_pt) * 0.5
                        } else {
                            0.0
                        };

                    words.push(LayoutWord {
                        glyphs: vec![LayoutGlyph {
                            byte_offset: byte_off,
                            ch,
                            font_family: run.font_family,
                            size_pt: run.size_pt,
                            color: run.color,
                            is_bold: run.is_bold,
                            is_italic: run.is_italic,
                            advance: space_adv,
                            rendered_x: 0.0,
                        }],
                        raw_width: space_adv,
                        max_size_pt: run.size_pt,
                        is_whitespace: true,
                        is_newline: false,
                        is_monospace: run.font_family.is_monospace(),
                    });
                    byte_off += ch_len;
                    continue;
                }

                let effective_family = if run.font_family == FontFamily::Spectral {
                    fonts.route_for_char(ch)
                } else {
                    run.font_family
                };

                let (font, needs_bold, _) =
                    fonts.resolve(effective_family, run.is_bold, run.is_italic);
                let advance = font.metrics(ch, run.size_pt).advance_width
                    + if needs_bold {
                        synth_bold_px(run.size_pt)
                    } else {
                        0.0
                    };

                if !effective_family.is_monospace() {
                    cur_word_mono = false;
                }
                if run.size_pt > cur_max_pt {
                    cur_max_pt = run.size_pt;
                }

                cur_glyphs.push(LayoutGlyph {
                    byte_offset: byte_off,
                    ch,
                    font_family: effective_family,
                    size_pt: run.size_pt,
                    color: run.color,
                    is_bold: run.is_bold,
                    is_italic: run.is_italic,
                    advance,
                    rendered_x: 0.0,
                });
                cur_width += advance;
                byte_off += ch_len;
            }
        }

        if !cur_glyphs.is_empty() {
            words.push(LayoutWord {
                glyphs: cur_glyphs,
                raw_width: cur_width,
                max_size_pt: cur_max_pt,
                is_whitespace: false,
                is_newline: false,
                is_monospace: cur_word_mono,
            });
        }

        let mut para_start = 0usize;
        while para_start < words.len() {
            let mut para_end = para_start;
            let mut has_prop_ink = false;
            let mut has_mono_space = false;

            while para_end < words.len() {
                let w = &words[para_end];
                if w.is_newline {
                    para_end += 1;
                    break;
                }
                if w.is_whitespace {
                    if w.is_monospace {
                        has_mono_space = true;
                    }
                } else if !w.is_monospace {
                    has_prop_ink = true;
                }
                para_end += 1;
            }

            if has_prop_ink && has_mono_space {
                for w in &mut words[para_start..para_end] {
                    if w.is_whitespace && w.is_monospace {
                        if let Some(g) = w.glyphs.first_mut() {
                            let (prop_font, _, _) =
                                fonts.resolve(FontFamily::Spectral, false, false);
                            let prop_space = prop_font.metrics(' ', g.size_pt).advance_width;
                            let clamped = g.advance.min(prop_space * 1.15);
                            g.advance = clamped;
                            w.raw_width = clamped;
                        }
                    }
                }
            }

            para_start = para_end;
        }

        words
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_corridor(
        &self,
        mut page: usize,
        mut y_in_page: f32,
        max_size_pt: f32,
        content_x: f32,
        content_w: f32,
        content_h: f32,
    ) -> (usize, f32, f32, f32) {
        const GUTTER: f32 = 14.0;
        const MIN_TEXT_CORRIDOR_PX: f32 = 120.0;

        let line_step = max_size_pt * 1.5;
        let ascender_h = max_size_pt * 0.80;
        let descender_h = max_size_pt * 0.25;

        let max_iters = self.plates.len() + 4;
        for _ in 0..max_iters {
            if y_in_page + descender_h > content_h {
                page += 1;
                y_in_page = line_step;
            }

            let text_top = y_in_page - ascender_h;
            let text_bottom = y_in_page + descender_h;

            let mut left_edge = content_x;
            let mut right_edge = content_x + content_w;
            let mut pushed_down = false;

            for plate in &self.plates {
                if plate.page_index != page {
                    continue;
                }
                let p_top = plate.rel_y;
                let p_bottom = plate.rel_y + plate.height;

                if text_bottom > (p_top + 2.0) && text_top < (p_bottom + 2.0) {
                    let p_left = plate.rel_x;
                    let p_right = plate.rel_x + plate.width;
                    let remaining_w = content_w - plate.width - GUTTER;

                    match plate.wrap {
                        ImageWrapMode::BlockCenter => {
                            let clear_y = p_bottom + ascender_h + 4.0;
                            if y_in_page < clear_y {
                                y_in_page = clear_y;
                                pushed_down = true;
                                break;
                            }
                        }
                        ImageWrapMode::FloatLeft => {
                            if remaining_w < MIN_TEXT_CORRIDOR_PX {
                                let clear_y = p_bottom + ascender_h + 4.0;
                                if y_in_page < clear_y {
                                    y_in_page = clear_y;
                                    pushed_down = true;
                                    break;
                                }
                            } else {
                                let candidate_left = content_x
                                    + (p_right + GUTTER)
                                        .min((content_w - MIN_TEXT_CORRIDOR_PX).max(0.0));
                                if candidate_left > left_edge {
                                    left_edge = candidate_left;
                                }
                            }
                        }
                        ImageWrapMode::FloatRight => {
                            if remaining_w < MIN_TEXT_CORRIDOR_PX {
                                let clear_y = p_bottom + ascender_h + 4.0;
                                if y_in_page < clear_y {
                                    y_in_page = clear_y;
                                    pushed_down = true;
                                    break;
                                }
                            } else {
                                let available =
                                    (p_left - GUTTER).max(MIN_TEXT_CORRIDOR_PX).min(content_w);
                                let candidate_right = content_x + available;
                                if candidate_right < right_edge {
                                    right_edge = candidate_right;
                                }
                            }
                        }
                    }
                }
            }

            if pushed_down {
                continue;
            }

            if (right_edge - left_edge) < MIN_TEXT_CORRIDOR_PX {
                let mut next_y = y_in_page + line_step;
                for plate in &self.plates {
                    if plate.page_index == page {
                        let p_top = plate.rel_y;
                        let p_bottom = plate.rel_y + plate.height;
                        if text_bottom > (p_top + 2.0) && text_top < (p_bottom + 2.0) {
                            let clear_y = p_bottom + ascender_h + 4.0;
                            if clear_y > next_y {
                                next_y = clear_y;
                            }
                        }
                    }
                }
                y_in_page = next_y;
                continue;
            }

            return (
                page,
                y_in_page,
                left_edge,
                (right_edge - left_edge).max(MIN_TEXT_CORRIDOR_PX),
            );
        }

        (page, y_in_page, content_x, content_w)
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_paged_lines(
        &self,
        words: &[LayoutWord],
        content_x: f32,
        content_y: f32,
        content_w: f32,
        content_h: f32,
        page_gap: f32,
        page_total_h: f32,
    ) -> (Vec<FormattedLine>, usize) {
        let mut lines = Vec::new();
        let mut cur_line_words: Vec<LayoutWord> = Vec::new();
        let mut cur_line_w = 0.0f32;
        let mut cur_max_pt = self.active_size;

        let init_pt = words
            .first()
            .map(|w| w.max_size_pt)
            .unwrap_or(self.active_size);
        let mut current_page = 0usize;
        let mut y_in_page = init_pt * 1.5;
        let mut line_byte_start = 0usize;
        let mut idx = 0usize;

        macro_rules! calc_absolute_y {
            ($p:expr, $y_in_p:expr) => {
                content_y + ($p as f32 * (page_total_h + page_gap)) + $y_in_p
            };
        }

        let (mut line_page, mut line_y, mut line_start_x, mut line_target_w) = self
            .resolve_corridor(
                current_page,
                y_in_page,
                init_pt,
                content_x,
                content_w,
                content_h,
            );
        current_page = line_page;
        y_in_page = line_y;

        while idx < words.len() {
            let word = &words[idx];

            if cur_line_words.is_empty() {
                cur_max_pt = word.max_size_pt.max(1.0);
                let (p, y, sx, tw) = self.resolve_corridor(
                    current_page,
                    y_in_page,
                    cur_max_pt,
                    content_x,
                    content_w,
                    content_h,
                );
                line_page = p;
                line_y = y;
                line_start_x = sx;
                line_target_w = tw;
                current_page = p;
                y_in_page = y;
            } else if word.max_size_pt > cur_max_pt {
                cur_max_pt = word.max_size_pt;
                let (p, y, sx, tw) = self.resolve_corridor(
                    line_page,
                    line_y,
                    cur_max_pt,
                    content_x,
                    content_w,
                    content_h,
                );
                line_page = p;
                line_y = y;
                line_start_x = sx;
                line_target_w = tw;
                current_page = p;
                y_in_page = y;
            }

            let line_step = cur_max_pt * 1.5;

            if word.is_newline {
                let nl_byte = word
                    .glyphs
                    .first()
                    .map(|g| g.byte_offset)
                    .unwrap_or(line_byte_start);
                let abs_y = calc_absolute_y!(line_page, line_y);
                let align = self.doc.alignment_at_offset(line_byte_start);

                lines.push(FormattedLine {
                    words: cur_line_words,
                    page_index: line_page,
                    start_x: line_start_x,
                    y_baseline: abs_y,
                    line_height: line_step,
                    target_width: line_target_w,
                    is_terminal: true,
                    byte_start: line_byte_start,
                    byte_end: nl_byte,
                    alignment: align,
                });

                cur_line_words = Vec::new();
                cur_line_w = 0.0;
                line_byte_start = nl_byte + 1;
                idx += 1;
                let next_pt = words
                    .get(idx)
                    .map(|w| w.max_size_pt)
                    .unwrap_or(self.active_size);
                y_in_page = line_y + (next_pt * 1.5).max(line_step * 0.5);
                cur_max_pt = next_pt;
                continue;
            }

            if !cur_line_words.is_empty() && (cur_line_w + word.raw_width) > line_target_w {
                let line_end_byte = cur_line_words
                    .last()
                    .and_then(|lw| lw.glyphs.last())
                    .map(|lg| lg.byte_offset + lg.ch.len_utf8())
                    .unwrap_or(line_byte_start);

                let abs_y = calc_absolute_y!(line_page, line_y);
                let align = self.doc.alignment_at_offset(line_byte_start);

                lines.push(FormattedLine {
                    words: cur_line_words,
                    page_index: line_page,
                    start_x: line_start_x,
                    y_baseline: abs_y,
                    line_height: line_step,
                    target_width: line_target_w,
                    is_terminal: false,
                    byte_start: line_byte_start,
                    byte_end: line_end_byte,
                    alignment: align,
                });

                cur_line_words = Vec::new();
                cur_line_w = 0.0;
                line_byte_start = line_end_byte;

                if word.is_whitespace {
                    if let Some(first_g) = word.glyphs.first() {
                        line_byte_start += first_g.ch.len_utf8();
                    }
                    idx += 1;
                }

                let next_pt = words
                    .get(idx)
                    .map(|w| w.max_size_pt)
                    .unwrap_or(self.active_size);
                y_in_page = line_y + line_step;
                cur_max_pt = next_pt;
                continue;
            }

            if word.raw_width > line_target_w && !word.is_whitespace {
                let chunk_pt = word.max_size_pt.max(1.0);
                let chunk_step = chunk_pt * 1.5;
                let mut glyph_idx = 0usize;

                while glyph_idx < word.glyphs.len() {
                    let (p, y, sx, tw) = self.resolve_corridor(
                        current_page,
                        y_in_page,
                        chunk_pt,
                        content_x,
                        content_w,
                        content_h,
                    );
                    current_page = p;
                    y_in_page = y;

                    let mut chunk_glyphs: Vec<LayoutGlyph> = Vec::new();
                    let mut chunk_w = 0.0f32;

                    while glyph_idx < word.glyphs.len() {
                        let g = &word.glyphs[glyph_idx];
                        if (chunk_w + g.advance) > tw && !chunk_glyphs.is_empty() {
                            break;
                        }
                        chunk_glyphs.push(g.clone());
                        chunk_w += g.advance;
                        glyph_idx += 1;
                    }

                    if !chunk_glyphs.is_empty() {
                        let c_end = chunk_glyphs
                            .last()
                            .map(|gl| gl.byte_offset + gl.ch.len_utf8())
                            .unwrap_or(line_byte_start);
                        let abs_y = calc_absolute_y!(current_page, y_in_page);
                        let align = self.doc.alignment_at_offset(line_byte_start);

                        lines.push(FormattedLine {
                            words: vec![LayoutWord {
                                glyphs: chunk_glyphs,
                                raw_width: chunk_w,
                                max_size_pt: chunk_pt,
                                is_whitespace: false,
                                is_newline: false,
                                is_monospace: word.is_monospace,
                            }],
                            page_index: current_page,
                            start_x: sx,
                            y_baseline: abs_y,
                            line_height: chunk_step,
                            target_width: tw,
                            is_terminal: false,
                            byte_start: line_byte_start,
                            byte_end: c_end,
                            alignment: align,
                        });

                        line_byte_start = c_end;
                        y_in_page += chunk_step;
                    }
                }
                idx += 1;
                continue;
            }

            cur_line_w += word.raw_width;
            cur_line_words.push(word.clone());
            idx += 1;
        }

        let final_pt = if cur_line_words.is_empty() {
            self.active_size
        } else {
            cur_max_pt
        };
        let (final_page, final_y, final_sx, final_tw) = self.resolve_corridor(
            current_page,
            y_in_page,
            final_pt,
            content_x,
            content_w,
            content_h,
        );
        let abs_y = calc_absolute_y!(final_page, final_y);
        let line_end_byte = self.doc.text.len();
        let align = self.doc.alignment_at_offset(line_byte_start);

        lines.push(FormattedLine {
            words: cur_line_words,
            page_index: final_page,
            start_x: final_sx,
            y_baseline: abs_y,
            line_height: final_pt * 1.5,
            target_width: final_tw,
            is_terminal: true,
            byte_start: line_byte_start,
            byte_end: line_end_byte,
            alignment: align,
        });

        (lines, final_page + 1)
    }
}

#[allow(clippy::too_many_arguments)]
fn render_plates(
    plates: &[EmbeddedPlate],
    mip_cache: &mut HashMap<u64, CachedPlateMip>,
    selected_plate_id: Option<u64>,
    fb: &mut [u32],
    fb_w: usize,
    fb_h: usize,
    paper: &PaperGeometry,
    scroll_y: f32,
    clip_min_y: isize,
    clip_max_y: isize,
) {
    if mip_cache.len() > plates.len() * 2 + 8 {
        mip_cache.retain(|id, _| plates.iter().any(|p| p.id == *id));
    }

    for plate in plates {
        let (dx, dy, pw, ph) = RichTextEngine::plate_screen_rect(plate, paper, scroll_y);
        if pw == 0 || ph == 0 || plate.img_w == 0 || plate.img_h == 0 {
            continue;
        }

        let x_start = (-dx).max(0) as usize;
        let x_end = ((fb_w as isize - dx).min(pw as isize)).max(0) as usize;
        let y_start = (clip_min_y - dy).max(0) as usize;
        let y_end = ((clip_max_y - dy).min(ph as isize)).max(0) as usize;

        if x_start < x_end && y_start < y_end {
            let needs_rebuild = match mip_cache.get(&plate.id) {
                Some(c) => {
                    !Arc::ptr_eq(&c.src_ref, &plate.pixels) || c.pw != pw || c.ph != ph
                }
                None => true,
            };

            if needs_rebuild {
                let mut scaled = vec![0u32; pw * ph];
                let u_step = ((plate.img_w as u64) << 16) / (pw as u64);
                let v_step = ((plate.img_h as u64) << 16) / (ph as u64);
                let max_sx = plate.img_w - 1;
                let max_sy = plate.img_h - 1;
                let mut all_opaque = true;

                let mut v_acc = 0u64;
                for iy in 0..ph {
                    let sy = ((v_acc >> 16) as usize).min(max_sy);
                    v_acc += v_step;
                    let src_row = sy * plate.img_w;
                    let dst_row = iy * pw;
                    let mut u_acc = 0u64;
                    for ix in 0..pw {
                        let sx = ((u_acc >> 16) as usize).min(max_sx);
                        u_acc += u_step;
                        let px = plate.pixels[src_row + sx];
                        if (px >> 24) < 255 {
                            all_opaque = false;
                        }
                        scaled[dst_row + ix] = px;
                    }
                }

                mip_cache.insert(
                    plate.id,
                    CachedPlateMip {
                        src_ref: Arc::clone(&plate.pixels),
                        pw,
                        ph,
                        all_opaque,
                        pixels: scaled,
                    },
                );
            }

            let mip = &mip_cache[&plate.id];
            let dst_x0 = (dx + x_start as isize) as usize;
            let span_len = x_end - x_start;

            if mip.all_opaque {
                for iy in y_start..y_end {
                    let py = (dy + iy as isize) as usize;
                    let dst_off = py * fb_w + dst_x0;
                    let src_off = iy * pw + x_start;
                    fb[dst_off..dst_off + span_len]
                        .copy_from_slice(&mip.pixels[src_off..src_off + span_len]);
                }
            } else {
                for iy in y_start..y_end {
                    let py = (dy + iy as isize) as usize;
                    let dst_slice = &mut fb[py * fb_w + dst_x0..py * fb_w + dst_x0 + span_len];
                    let src_slice = &mip.pixels[iy * pw + x_start..iy * pw + x_end];
                    for (dst_px, &pixel) in dst_slice.iter_mut().zip(src_slice.iter()) {
                        let alpha = (pixel >> 24) as u8;
                        if alpha == 255 {
                            *dst_px = pixel;
                        } else if alpha > 0 {
                            *dst_px = blend_8bit(*dst_px, pixel & 0x00FFFFFF, alpha);
                        }
                    }
                }
            }
        }

        if selected_plate_id == Some(plate.id) {
            draw_rect_border(fb, fb_w, fb_h, dx, dy, pw, ph, 0x0000E5FF);

            let grip_y = dy - 16;
            if grip_y >= clip_min_y && grip_y < clip_max_y {
                fill_rect(fb, fb_w, fb_h, dx, grip_y, pw, 16, 0x0000E5FF);
                draw_rect_border(fb, fb_w, fb_h, dx, grip_y, pw, 16, 0x00FFFFFF);

                let g_mid_x = dx + (pw as isize) / 2;
                let g_mid_y = grip_y + 8;
                draw_hairline_h(
                    fb,
                    fb_w,
                    fb_h,
                    g_mid_x - 6,
                    g_mid_x + 7,
                    g_mid_y,
                    0x00FFFFFF,
                );
                draw_hairline_v(
                    fb,
                    fb_w,
                    fb_h,
                    g_mid_x,
                    g_mid_y - 4,
                    g_mid_y + 5,
                    0x00FFFFFF,
                );
            }

            let half_w = pw as isize / 2;
            let half_h = ph as isize / 2;
            let handles = [
                (dx, dy),
                (dx + half_w, dy),
                (dx + pw as isize, dy),
                (dx + pw as isize, dy + half_h),
                (dx + pw as isize, dy + ph as isize),
                (dx + half_w, dy + ph as isize),
                (dx, dy + ph as isize),
                (dx, dy + half_h),
            ];

            for (hx, hy) in handles {
                fill_rect(fb, fb_w, fb_h, hx - 3, hy - 3, 7, 7, 0x0000E5FF);
                draw_rect_border(fb, fb_w, fb_h, hx - 3, hy - 3, 7, 7, 0x00FFFFFF);
            }
        }
    }
}

#[inline(always)]
fn resolve_render_color(color: u32, is_dark_mode: bool) -> u32 {
    if !is_dark_mode {
        return color;
    }
    for i in 0..8 {
        if color == INKS_DAY[i] {
            return INKS_NIGHT[i];
        }
    }
    if color == 0x00161412 || color == 0x00000000 || color == 0x001A1A1A {
        0x00D4D4D4
    } else {
        color
    }
}

#[inline(always)]
fn hoist_row_shift(shift: f32) -> (isize, u32, u32) {
    let s_floor = shift.floor() as isize;
    let s_frac = shift - s_floor as f32;
    if s_frac <= 0.001 {
        (-s_floor, 256, 0)
    } else {
        let w1 = ((1.0 - s_frac) * 256.0).round() as u32;
        (-s_floor - 1, 256 - w1, w1)
    }
}

#[inline(always)]
fn sample_hoisted_cov(
    bitmap: &[u8],
    src_row: usize,
    width: usize,
    col: isize,
    x_off: isize,
    w0: u32,
    w1: u32,
) -> u8 {
    let x0 = col + x_off;
    let c0 = if x0 >= 0 && (x0 as usize) < width {
        bitmap[src_row + x0 as usize] as u32
    } else {
        0
    };
    if w1 == 0 {
        return c0 as u8;
    }
    let x1 = x0 + 1;
    let c1 = if x1 >= 0 && (x1 as usize) < width {
        bitmap[src_row + x1 as usize] as u32
    } else {
        0
    };
    ((c0 * w0 + c1 * w1 + 128) >> 8).min(255) as u8
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn blit_clipped_glyph_velvet(
    fb: &mut [u32],
    fb_w: usize,
    glyph_cache: &mut GlyphCache,
    font: &Font,
    g: &LayoutGlyph,
    pen_x: f32,
    baseline_y: f32,
    draw_color: u32,
    clip_min_y: isize,
    clip_max_y: isize,
    needs_bold: bool,
    needs_slant: bool,
    stem_darken: bool,
) {
    let (metrics, bitmap) = glyph_cache.get_or_rasterize(
        font,
        g.font_family,
        g.is_bold,
        g.is_italic,
        g.ch,
        g.size_pt,
    );
    if metrics.width == 0 || metrics.height == 0 {
        return;
    }

    let raw_gx = pen_x + metrics.xmin as f32;
    let base_gx = raw_gx.floor() as isize;
    let frac_x = raw_gx - raw_gx.floor();
    let base_gy =
        (baseline_y.round() as isize) - (metrics.ymin + metrics.height as i32) as isize;

    let y_start = (clip_min_y - base_gy).max(0) as usize;
    let y_end = ((clip_max_y - base_gy).min(metrics.height as isize)).max(0) as usize;
    if y_start >= y_end {
        return;
    }

    let bold_px = if needs_bold { synth_bold_px(g.size_pt) } else { 0.0 };
    let max_slant_px = if needs_slant {
        ((metrics.height as f32) * 0.20).ceil() as isize
    } else {
        0
    };
    let col_max = metrics.width as isize + bold_px.ceil() as isize + max_slant_px + 1;
    let col_start = (-base_gx).max(0);
    let col_end = (fb_w as isize - 1 - base_gx).min(col_max);
    if col_start > col_end {
        return;
    }

    let fg_r2 = GAMMA_SQR[((draw_color >> 16) & 0xFF) as usize] as u32;
    let fg_g2 = GAMMA_SQR[((draw_color >> 8) & 0xFF) as usize] as u32;
    let fg_b2 = GAMMA_SQR[(draw_color & 0xFF) as usize] as u32;

    for row in y_start..y_end {
        let py = (base_gy + row as isize) as usize;
        let dst_row = py * fb_w;
        let src_row = row * metrics.width;
        let shift = if needs_slant {
            ((metrics.height - row) as f32) * 0.20 + frac_x
        } else {
            frac_x
        };
        let (x_off, w0, w1) = hoist_row_shift(shift);
        let bold_a = if needs_bold {
            Some(hoist_row_shift(shift + bold_px))
        } else {
            None
        };
        let bold_b = if needs_bold && bold_px > 1.0 {
            Some(hoist_row_shift(shift + bold_px * 0.5))
        } else {
            None
        };

        for col in col_start..=col_end {
            let mut cov =
                sample_hoisted_cov(bitmap, src_row, metrics.width, col, x_off, w0, w1);
            if let Some((bx, bw0, bw1)) = bold_a {
                cov = cov.max(sample_hoisted_cov(
                    bitmap,
                    src_row,
                    metrics.width,
                    col,
                    bx,
                    bw0,
                    bw1,
                ));
            }
            if let Some((bx, bw0, bw1)) = bold_b {
                cov = cov.max(sample_hoisted_cov(
                    bitmap,
                    src_row,
                    metrics.width,
                    col,
                    bx,
                    bw0,
                    bw1,
                ));
            }

            if cov > 1 {
                let adj = if stem_darken { DARK_INK_COV[cov as usize] } else { cov };
                let idx = dst_row + (base_gx + col) as usize;
                fb[idx] = GammaLut::blend_gamma_precomputed(
                    fb[idx],
                    draw_color,
                    fg_r2,
                    fg_g2,
                    fg_b2,
                    adj,
                );
            }
        }
    }
}
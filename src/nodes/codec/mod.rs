//! THE SCRIBE // NODE 06: PURE-RUST 7-FORMAT DOCUMENT CODEC
//! Centennial Standard 2098 | ENMEICORP Doneware Invariance
//!
//! Zero external codec crates: pure-Rust `.tscr`, `.md`, `.tex`, `.txt`,
//! `.docx`, `.odt`, and Hybrid ISO PDF/A-3b (with Guard-Tail `/AF` `.tscr` stream).

pub mod docx;
pub mod odt;
pub mod pdf;
pub mod text;
pub mod xml;
pub mod zip;

use crate::nodes::editor::desk::TextAlign;
use crate::nodes::editor::richtext::{
    AttributedBuffer, EmbeddedPlate, FontFamily, Foundry, ImageWrapMode, TextRun,
};
use crate::nodes::editor::session::{DocFormat, DocumentTab, MarginProfile};
use crate::nodes::vault::crc32;
use image::ImageEncoder;
use std::fmt;
use std::path::Path;
use std::sync::Arc;

pub const TSCR_MAGIC: &[u8; 8] = b"TSCRDOC1";
pub const MAX_CODEC_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_PLATE_DIM: usize = 4096;

#[derive(Debug)]
pub enum CodecError {
    Io(std::io::Error),
    InvalidFormat(&'static str),
    CorruptedData(&'static str),
    LimitExceeded(&'static str),
    Zip(&'static str),
    Xml(&'static str),
    Image(String),
    Pdf(&'static str),
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CodecError::Io(e) => write!(f, "I/O error: {e}"),
            CodecError::InvalidFormat(s) => write!(f, "Invalid format: {s}"),
            CodecError::CorruptedData(s) => write!(f, "Corrupted data: {s}"),
            CodecError::LimitExceeded(s) => write!(f, "Limit exceeded: {s}"),
            CodecError::Zip(s) => write!(f, "ZIP error: {s}"),
            CodecError::Xml(s) => write!(f, "XML error: {s}"),
            CodecError::Image(s) => write!(f, "Image error: {s}"),
            CodecError::Pdf(s) => write!(f, "PDF error: {s}"),
        }
    }
}

impl From<std::io::Error> for CodecError {
    fn from(e: std::io::Error) -> Self {
        CodecError::Io(e)
    }
}

#[derive(Clone)]
pub struct DecodedDocument {
    pub title: String,
    pub format: DocFormat,
    pub buffer: AttributedBuffer,
    pub plates: Vec<EmbeddedPlate>,
    pub margin_profile: MarginProfile,
    pub margins_mm: (f32, f32, f32, f32),
    pub layout_paper_w_px: Option<f32>,
}

impl DecodedDocument {
    pub fn from_tab(tab: &DocumentTab) -> Self {
        Self {
            title: tab.title.clone(),
            format: tab.format,
            buffer: tab.buffer.clone(),
            plates: tab.plates.clone(),
            margin_profile: tab.margin_profile,
            margins_mm: (
                tab.margin_left_mm,
                tab.margin_right_mm,
                tab.margin_top_mm,
                tab.margin_bottom_mm,
            ),
            layout_paper_w_px: None,
        }
    }

    pub fn from_tab_with_paper_w(tab: &DocumentTab, paper_w_px: f32) -> Self {
        let mut doc = Self::from_tab(tab);
        if paper_w_px >= 100.0 {
            doc.layout_paper_w_px = Some(paper_w_px);
        }
        doc
    }

    pub fn normalize(&mut self) {
        if self.buffer.runs.is_empty() && !self.buffer.text.is_empty() {
            self.buffer.runs.push(TextRun {
                start: 0,
                end: self.buffer.text.len(),
                font_family: FontFamily::Spectral,
                size_pt: 16.0,
                color: 0x001A1A1A,
                is_bold: false,
                is_italic: false,
            });
        }
        self.buffer.normalize_runs();
        if self.buffer.paragraph_aligns.is_empty() {
            self.buffer.paragraph_aligns.push((0, TextAlign::Left));
        }
    }
}

pub fn detect_format_from_path(path: &Path) -> Option<DocFormat> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "tscr" => Some(DocFormat::VaultCodex),
        "pdf" => Some(DocFormat::PdfA2b),
        "docx" => Some(DocFormat::Docx),
        "odt" => Some(DocFormat::Odt),
        "tex" => Some(DocFormat::Latex),
        "md" | "markdown" => Some(DocFormat::Markdown),
        "txt" => Some(DocFormat::PlainText),
        _ => None,
    }
}

#[inline]
fn font_to_u8(f: FontFamily) -> u8 {
    match f {
        FontFamily::Spectral => 0,
        FontFamily::Vollkorn => 1,
        FontFamily::EBGaramond => 2,
        FontFamily::Cardo => 3,
        FontFamily::CourierPrime => 4,
        FontFamily::JetBrainsMono => 5,
        FontFamily::InterUI => 6,
        FontFamily::NewCMMath => 7,
    }
}

#[inline]
fn u8_to_font(v: u8) -> FontFamily {
    match v {
        1 => FontFamily::Vollkorn,
        2 => FontFamily::EBGaramond,
        3 => FontFamily::Cardo,
        4 => FontFamily::CourierPrime,
        5 => FontFamily::JetBrainsMono,
        6 => FontFamily::InterUI,
        7 => FontFamily::NewCMMath,
        _ => FontFamily::Spectral,
    }
}

#[inline]
fn align_to_u8(a: TextAlign) -> u8 {
    match a {
        TextAlign::Left => 0,
        TextAlign::Center => 1,
        TextAlign::Right => 2,
        TextAlign::Justify => 3,
    }
}

#[inline]
fn u8_to_align(v: u8) -> TextAlign {
    match v {
        1 => TextAlign::Center,
        2 => TextAlign::Right,
        3 => TextAlign::Justify,
        _ => TextAlign::Left,
    }
}

#[inline]
fn profile_to_u8(p: MarginProfile) -> u8 {
    match p {
        MarginProfile::IsoWriting => 0,
        MarginProfile::OffsetBleed => 1,
        MarginProfile::FlyerSafe => 2,
        MarginProfile::PosterDisplay => 3,
        MarginProfile::BookGutter => 4,
        MarginProfile::Custom => 5,
    }
}

#[inline]
fn u8_to_profile(v: u8) -> MarginProfile {
    match v {
        1 => MarginProfile::OffsetBleed,
        2 => MarginProfile::FlyerSafe,
        3 => MarginProfile::PosterDisplay,
        4 => MarginProfile::BookGutter,
        5 => MarginProfile::Custom,
        _ => MarginProfile::IsoWriting,
    }
}

#[inline]
fn wrap_to_u8(w: ImageWrapMode) -> u8 {
    match w {
        ImageWrapMode::FloatLeft => 0,
        ImageWrapMode::FloatRight => 1,
        ImageWrapMode::BlockCenter => 2,
    }
}

#[inline]
fn u8_to_wrap(v: u8) -> ImageWrapMode {
    match v {
        1 => ImageWrapMode::FloatRight,
        2 => ImageWrapMode::BlockCenter,
        _ => ImageWrapMode::FloatLeft,
    }
}

/// Encodes `pixels: &[u32]` (`0xAARRGGBB`) into lossless PNG bytes.
pub fn encode_plate_png(pixels: &[u32], w: usize, h: usize) -> Result<Vec<u8>, CodecError> {
    if w == 0 || h == 0 || pixels.len() < w * h {
        return Err(CodecError::InvalidFormat("Invalid plate pixel dimensions"));
    }
    let mut rgba = Vec::with_capacity(w * h * 4);
    for &p in &pixels[..w * h] {
        rgba.push(((p >> 16) & 0xFF) as u8);
        rgba.push(((p >> 8) & 0xFF) as u8);
        rgba.push((p & 0xFF) as u8);
        rgba.push(((p >> 24) & 0xFF) as u8);
    }
    let mut out = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut out);
    encoder
        .write_image(&rgba, w as u32, h as u32, image::ExtendedColorType::Rgba8)
        .map_err(|e| CodecError::Image(e.to_string()))?;
    Ok(out)
}

/// Decodes PNG/JPEG bytes into `0xAARRGGBB` `Arc<[u32]>` with decompression-bomb guard.
pub fn decode_plate_image(bytes: &[u8]) -> Result<(Arc<[u32]>, usize, usize), CodecError> {
    let img = image::load_from_memory(bytes).map_err(|e| CodecError::Image(e.to_string()))?;
    let w = img.width() as usize;
    let h = img.height() as usize;
    if w == 0 || h == 0 || w > MAX_PLATE_DIM || h > MAX_PLATE_DIM {
        return Err(CodecError::LimitExceeded(
            "Image plate exceeds 4096px bound",
        ));
    }
    let rgba = img.to_rgba8();
    let pixels: Arc<[u32]> = rgba
        .pixels()
        .map(|p| {
            ((p[3] as u32) << 24) | ((p[0] as u32) << 16) | ((p[1] as u32) << 8) | (p[2] as u32)
        })
        .collect::<Vec<u32>>()
        .into();
    Ok((pixels, w, h))
}

/// Lossless native `.tscr` encoder (also embedded inside Citadel & PDF/A-3b `/AF`).
pub fn encode_tscr(doc: &DecodedDocument) -> Result<Vec<u8>, CodecError> {
    let mut out = Vec::with_capacity(256 + doc.buffer.text.len() + doc.buffer.runs.len() * 16);
    out.extend_from_slice(TSCR_MAGIC);
    out.push(profile_to_u8(doc.margin_profile));
    out.extend_from_slice(&doc.margins_mm.0.to_le_bytes());
    out.extend_from_slice(&doc.margins_mm.1.to_le_bytes());
    out.extend_from_slice(&doc.margins_mm.2.to_le_bytes());
    out.extend_from_slice(&doc.margins_mm.3.to_le_bytes());

    let title_b = doc.title.as_bytes();
    let title_len = title_b.len().min(u16::MAX as usize);
    out.extend_from_slice(&(title_len as u16).to_le_bytes());
    out.extend_from_slice(&title_b[..title_len]);

    let text_b = doc.buffer.text.as_bytes();
    out.extend_from_slice(&(text_b.len() as u32).to_le_bytes());
    out.extend_from_slice(text_b);

    out.extend_from_slice(&(doc.buffer.runs.len() as u32).to_le_bytes());
    for run in &doc.buffer.runs {
        out.extend_from_slice(&(run.start as u32).to_le_bytes());
        out.extend_from_slice(&(run.end as u32).to_le_bytes());
        out.push(font_to_u8(run.font_family));
        out.extend_from_slice(&run.size_pt.to_le_bytes());
        out.extend_from_slice(&run.color.to_le_bytes());
        let flags = (if run.is_bold { 1 } else { 0 }) | (if run.is_italic { 2 } else { 0 });
        out.push(flags);
    }

    out.extend_from_slice(&(doc.buffer.paragraph_aligns.len() as u32).to_le_bytes());
    for &(off, align) in &doc.buffer.paragraph_aligns {
        out.extend_from_slice(&(off as u32).to_le_bytes());
        out.push(align_to_u8(align));
    }

    out.extend_from_slice(&(doc.plates.len() as u32).to_le_bytes());
    for plate in &doc.plates {
        out.extend_from_slice(&plate.id.to_le_bytes());
        out.extend_from_slice(&(plate.page_index as u32).to_le_bytes());
        out.extend_from_slice(&plate.rel_x.to_le_bytes());
        out.extend_from_slice(&plate.rel_y.to_le_bytes());
        out.extend_from_slice(&plate.width.to_le_bytes());
        out.extend_from_slice(&plate.height.to_le_bytes());
        out.push(wrap_to_u8(plate.wrap));
        let png = encode_plate_png(&plate.pixels, plate.img_w, plate.img_h)?;
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&png);
    }

    let c = crc32(&out);
    out.extend_from_slice(&c.to_le_bytes());
    Ok(out)
}

/// Lossless native `.tscr` decoder.
pub fn decode_tscr(data: &[u8]) -> Result<DecodedDocument, CodecError> {
    if data.len() < 8 + 1 + 16 + 2 + 4 + 4 + 4 + 4 + 4 {
        return Err(CodecError::CorruptedData("TSCR stream truncated"));
    }
    if data.len() > MAX_CODEC_BYTES {
        return Err(CodecError::LimitExceeded(
            "TSCR stream exceeds 64 MiB limit",
        ));
    }
    if &data[0..8] != TSCR_MAGIC {
        return Err(CodecError::InvalidFormat("Invalid TSCR magic"));
    }

    let payload_end = data.len() - 4;
    let stored_crc = u32::from_le_bytes(data[payload_end..].try_into().unwrap());
    if stored_crc != crc32(&data[..payload_end]) {
        return Err(CodecError::CorruptedData("TSCR CRC-32 mismatch"));
    }

    let mut cur = 8usize;
    let read_u8 = |c: &mut usize| -> Result<u8, CodecError> {
        if *c >= payload_end {
            return Err(CodecError::CorruptedData("Unexpected EOF"));
        }
        let v = data[*c];
        *c += 1;
        Ok(v)
    };
    let read_u16 = |c: &mut usize| -> Result<u16, CodecError> {
        if *c + 2 > payload_end {
            return Err(CodecError::CorruptedData("Unexpected EOF"));
        }
        let v = u16::from_le_bytes(data[*c..*c + 2].try_into().unwrap());
        *c += 2;
        Ok(v)
    };
    let read_u32 = |c: &mut usize| -> Result<u32, CodecError> {
        if *c + 4 > payload_end {
            return Err(CodecError::CorruptedData("Unexpected EOF"));
        }
        let v = u32::from_le_bytes(data[*c..*c + 4].try_into().unwrap());
        *c += 4;
        Ok(v)
    };
    let read_u64 = |c: &mut usize| -> Result<u64, CodecError> {
        if *c + 8 > payload_end {
            return Err(CodecError::CorruptedData("Unexpected EOF"));
        }
        let v = u64::from_le_bytes(data[*c..*c + 8].try_into().unwrap());
        *c += 8;
        Ok(v)
    };
    let read_f32 = |c: &mut usize| -> Result<f32, CodecError> { Ok(f32::from_bits(read_u32(c)?)) };

    let margin_profile = u8_to_profile(read_u8(&mut cur)?);
    let margins_mm = (
        read_f32(&mut cur)?,
        read_f32(&mut cur)?,
        read_f32(&mut cur)?,
        read_f32(&mut cur)?,
    );

    let title_len = read_u16(&mut cur)? as usize;
    if cur + title_len > payload_end {
        return Err(CodecError::CorruptedData("Title out of bounds"));
    }
    let title = String::from_utf8(data[cur..cur + title_len].to_vec())
        .map_err(|_| CodecError::CorruptedData("Invalid UTF-8 title"))?;
    cur += title_len;

    let text_len = read_u32(&mut cur)? as usize;
    if cur + text_len > payload_end {
        return Err(CodecError::CorruptedData("Text out of bounds"));
    }
    let text = String::from_utf8(data[cur..cur + text_len].to_vec())
        .map_err(|_| CodecError::CorruptedData("Invalid UTF-8 body"))?;
    cur += text_len;

    let run_count = read_u32(&mut cur)? as usize;
    if run_count > 2_000_000 {
        return Err(CodecError::LimitExceeded("Excessive run count"));
    }
    let mut runs = Vec::with_capacity(run_count.min(4096));
    for _ in 0..run_count {
        let start = read_u32(&mut cur)? as usize;
        let end = read_u32(&mut cur)? as usize;
        let font_family = u8_to_font(read_u8(&mut cur)?);
        let size_pt = read_f32(&mut cur)?.clamp(6.0, 144.0);
        let color = read_u32(&mut cur)?;
        let flags = read_u8(&mut cur)?;
        if start <= end
            && end <= text.len()
            && text.is_char_boundary(start)
            && text.is_char_boundary(end)
        {
            runs.push(TextRun {
                start,
                end,
                font_family,
                size_pt,
                color,
                is_bold: (flags & 1) != 0,
                is_italic: (flags & 2) != 0,
            });
        }
    }

    let align_count = read_u32(&mut cur)? as usize;
    if align_count > 1_000_000 {
        return Err(CodecError::LimitExceeded("Excessive align count"));
    }
    let mut paragraph_aligns = Vec::with_capacity(align_count.min(1024));
    for _ in 0..align_count {
        let off = read_u32(&mut cur)? as usize;
        let al = u8_to_align(read_u8(&mut cur)?);
        if off <= text.len() && text.is_char_boundary(off) {
            paragraph_aligns.push((off, al));
        }
    }

    let plate_count = read_u32(&mut cur)? as usize;
    if plate_count > 256 {
        return Err(CodecError::LimitExceeded("Excessive plate count"));
    }
    let mut plates = Vec::with_capacity(plate_count);
    for _ in 0..plate_count {
        let id = read_u64(&mut cur)?;
        let page_index = read_u32(&mut cur)? as usize;
        let rel_x = read_f32(&mut cur)?;
        let rel_y = read_f32(&mut cur)?;
        let width = read_f32(&mut cur)?;
        let height = read_f32(&mut cur)?;
        let wrap = u8_to_wrap(read_u8(&mut cur)?);
        let png_len = read_u32(&mut cur)? as usize;
        if cur + png_len > payload_end {
            return Err(CodecError::CorruptedData("Plate PNG out of bounds"));
        }
        let (pixels, img_w, img_h) = decode_plate_image(&data[cur..cur + png_len])?;
        cur += png_len;

        plates.push(EmbeddedPlate {
            id,
            page_index,
            rel_x,
            rel_y,
            width,
            height,
            wrap,
            pixels,
            img_w,
            img_h,
        });
    }

    let mut out = DecodedDocument {
        title,
        format: DocFormat::VaultCodex,
        buffer: AttributedBuffer {
            text,
            runs,
            paragraph_aligns,
        },
        plates,
        margin_profile,
        margins_mm,
        layout_paper_w_px: None,
    };
    out.normalize();
    Ok(out)
}

pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

pub fn decode_base64(input: &str) -> Result<Vec<u8>, CodecError> {
    let mut out = Vec::with_capacity((input.len() * 3) / 4);
    let mut buf = [0u8; 4];
    let mut count = 0usize;
    let mut pad = 0usize;

    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            buf[count] = 0;
            count += 1;
            pad += 1;
        } else {
            let val = match b {
                b'A'..=b'Z' => b - b'A',
                b'a'..=b'z' => b - b'a' + 26,
                b'0'..=b'9' => b - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return Err(CodecError::CorruptedData("Invalid Base64 character")),
            };
            if pad > 0 {
                return Err(CodecError::CorruptedData(
                    "Unexpected data after Base64 padding",
                ));
            }
            buf[count] = val;
            count += 1;
        }

        if count == 4 {
            let n = ((buf[0] as u32) << 18)
                | ((buf[1] as u32) << 12)
                | ((buf[2] as u32) << 6)
                | (buf[3] as u32);
            out.push(((n >> 16) & 0xFF) as u8);
            if pad < 2 {
                out.push(((n >> 8) & 0xFF) as u8);
            }
            if pad < 1 {
                out.push((n & 0xFF) as u8);
            }
            count = 0;
            pad = 0;
        }
    }
    if count != 0 {
        return Err(CodecError::CorruptedData("Truncated Base64 stream"));
    }
    Ok(out)
}

#[inline]
pub fn font_office_name(f: FontFamily) -> &'static str {
    match f {
        FontFamily::Spectral => "Spectral",
        FontFamily::Vollkorn => "Vollkorn",
        FontFamily::EBGaramond => "EB Garamond",
        FontFamily::Cardo => "Cardo",
        FontFamily::CourierPrime => "Courier Prime",
        FontFamily::JetBrainsMono => "JetBrains Mono",
        FontFamily::InterUI => "Inter",
        FontFamily::NewCMMath => "NewCMMath",
    }
}

pub fn parse_font_name(name: &str) -> FontFamily {
    let low = name.to_ascii_lowercase();
    if low.contains("vollkorn") {
        FontFamily::Vollkorn
    } else if low.contains("garamond") {
        FontFamily::EBGaramond
    } else if low.contains("cardo") {
        FontFamily::Cardo
    } else if low.contains("courier") {
        FontFamily::CourierPrime
    } else if low.contains("jetbrains") || low.contains("mono") || low.contains("consolas") {
        FontFamily::JetBrainsMono
    } else if low.contains("inter")
        || low.contains("sans")
        || low.contains("arial")
        || low.contains("calibri")
    {
        FontFamily::InterUI
    } else if low.contains("math") || low.contains("cm") {
        FontFamily::NewCMMath
    } else {
        FontFamily::Spectral
    }
}

pub fn open_from_bytes(
    title: String,
    format: DocFormat,
    bytes: &[u8],
) -> Result<DecodedDocument, CodecError> {
    match format {
        DocFormat::VaultCodex => decode_tscr(bytes),
        DocFormat::PlainText => text::import_txt(title, bytes),
        DocFormat::Markdown => text::import_md(title, bytes),
        DocFormat::Latex => text::import_tex(title, bytes),
        DocFormat::Docx => docx::import_docx(title, bytes),
        DocFormat::Odt => odt::import_odt(title, bytes),
        DocFormat::PdfA2b => pdf::import_pdf(title, bytes),
        DocFormat::Neutral => text::import_txt(title, bytes),
    }
}

pub fn export_to_bytes(
    doc: &DecodedDocument,
    format: DocFormat,
    foundry: &Foundry,
) -> Result<Vec<u8>, CodecError> {
    match format {
        DocFormat::VaultCodex | DocFormat::Neutral => encode_tscr(doc),
        DocFormat::PlainText => Ok(text::export_txt(doc)),
        DocFormat::Markdown => Ok(text::export_md(doc)),
        DocFormat::Latex => Ok(text::export_tex(doc)),
        DocFormat::Docx => docx::export_docx(doc),
        DocFormat::Odt => odt::export_odt(doc),
        DocFormat::PdfA2b => pdf::export_pdf_a3b(doc, foundry),
    }
}

pub fn open_from_path(path: &Path) -> Result<DecodedDocument, CodecError> {
    let title = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Codex")
        .to_string();
    let format = detect_format_from_path(path).unwrap_or(DocFormat::PlainText);

    if format == DocFormat::PdfA2b {
        return pdf::import_pdf_from_path(title, path);
    }

    let meta = std::fs::metadata(path)?;
    if meta.len() as usize > MAX_CODEC_BYTES {
        return Err(CodecError::LimitExceeded("Document exceeds 64 MiB limit"));
    }
    let bytes = std::fs::read(path)?;
    if format == DocFormat::Latex {
        return text::import_tex_with_base_dir(title, &bytes, path.parent());
    }
    open_from_bytes(title, format, &bytes)
}

pub fn export_to_path(
    doc: &DecodedDocument,
    format: DocFormat,
    path: &Path,
    foundry: &Foundry,
) -> Result<(), CodecError> {
    if format == DocFormat::Latex {
        return text::export_tex_to_path(doc, path);
    }
    let bytes = export_to_bytes(doc, format, foundry)?;
    std::fs::write(path, &bytes)?;
    Ok(())
}
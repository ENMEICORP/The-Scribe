//! Pure-Rust Hybrid ISO 19005-3 (PDF/A-3b) Writer & Guard-Tail Scribe-Only PDF Reader
//! - Export: A4 vector PDF/A-3b with embedded `/Type0` Unicode fonts (`Foundry`),
//!   sRGB ICC `/OutputIntent`, XMP `pdfaid:part = 3`, `/XObject /Image` (+ `/SMask`),
//!   exact A4 plate scaling + corridor text avoidance, and `/AF` lossless `.tscr` `/Source`
//!   stream (`codex.tscr`) placed at the tail with `%TSCR_TAIL:...` right before `xref`.
//! - Import: Strict Scribe-only Guard-Tail reader (< 1 ms, zero foreign PDF parsing).

use super::xml::escape_xml;
use super::{CodecError, DecodedDocument, MAX_CODEC_BYTES, TSCR_MAGIC, decode_tscr, encode_tscr};
use crate::nodes::editor::desk::TextAlign;
use crate::nodes::editor::richtext::{FontFamily, FontSet, Foundry, ImageWrapMode, TextRun};
use crate::nodes::vault::crc32;
use image::ExtendedColorType;
use image::codecs::jpeg::JpegEncoder;
use miniz_oxide::deflate::compress_to_vec_zlib;
use miniz_oxide::inflate::decompress_to_vec_zlib_with_limit;
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as FmtWrite;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const MM_TO_PT: f32 = 72.0 / 25.4;
const A4_W_PT: f32 = 210.0 * MM_TO_PT; // 595.2756
const A4_H_PT: f32 = 297.0 * MM_TO_PT; // 841.8898
const TAIL_SCAN_BYTES: usize = 4096;
const DCT_PLATE_PIXEL_THRESHOLD: usize = 32_768;
const FOREIGN_PDF_ERR: &str =
    "Unsupported foreign PDF: only PDFs created by The Scribe can be opened";

// =========================================================================
// MINIMAL PURE-RUST sRGB v2.1 ICC PROFILE (FOR PDF/A-3b OUTPUTINTENT)
// =========================================================================

fn build_minimal_srgb_icc() -> Vec<u8> {
    let mut tags: Vec<(&[u8; 4], Vec<u8>)> = Vec::new();

    let push_xyz = |x: i32, y: i32, z: i32| -> Vec<u8> {
        let mut b = Vec::with_capacity(20);
        b.extend_from_slice(b"XYZ \0\0\0\0");
        b.extend_from_slice(&x.to_be_bytes());
        b.extend_from_slice(&y.to_be_bytes());
        b.extend_from_slice(&z.to_be_bytes());
        b
    };
    let push_curv_gamma22 = || -> Vec<u8> {
        let mut b = Vec::with_capacity(14);
        b.extend_from_slice(b"curv\0\0\0\0");
        b.extend_from_slice(&1u32.to_be_bytes());
        b.extend_from_slice(&0x0233u16.to_be_bytes());
        b
    };
    let push_text_desc = |label: &[u8]| -> Vec<u8> {
        let mut b = vec![0u8; 90 + label.len() + 1];
        b[0..4].copy_from_slice(b"desc");
        b[8..12].copy_from_slice(&((label.len() + 1) as u32).to_be_bytes());
        b[12..12 + label.len()].copy_from_slice(label);
        b
    };
    let push_text = |txt: &[u8]| -> Vec<u8> {
        let mut b = Vec::with_capacity(8 + txt.len() + 1);
        b.extend_from_slice(b"text\0\0\0\0");
        b.extend_from_slice(txt);
        b.push(0);
        b
    };

    tags.push((b"desc", push_text_desc(b"sRGB IEC61966-2.1")));
    tags.push((b"cprt", push_text(b"Public Domain")));
    tags.push((b"wtpt", push_xyz(0x0000_F352, 0x0001_0000, 0x0001_16CC)));
    tags.push((b"bkpt", push_xyz(0, 0, 0)));
    tags.push((b"rXYZ", push_xyz(0x0000_6FA2, 0x0000_38F5, 0x0000_0390)));
    tags.push((b"gXYZ", push_xyz(0x0000_6299, 0x0000_B785, 0x0000_18DA)));
    tags.push((b"bXYZ", push_xyz(0x0000_24A0, 0x0000_0F84, 0x0000_B6CF)));
    tags.push((b"rTRC", push_curv_gamma22()));
    tags.push((b"gTRC", push_curv_gamma22()));
    tags.push((b"bTRC", push_curv_gamma22()));

    let header_and_table = 128 + 4 + tags.len() * 12;
    let mut data_buf = Vec::new();
    let mut table_entries: Vec<(&[u8; 4], u32, u32)> = Vec::with_capacity(tags.len());

    for (sig, payload) in tags {
        let off = (header_and_table + data_buf.len()) as u32;
        let len = payload.len() as u32;
        data_buf.extend_from_slice(&payload);
        while data_buf.len() % 4 != 0 {
            data_buf.push(0);
        }
        table_entries.push((sig, off, len));
    }

    let total_size = (header_and_table + data_buf.len()) as u32;
    let mut out = vec![0u8; 128];
    out[0..4].copy_from_slice(&total_size.to_be_bytes());
    out[4..8].copy_from_slice(b"none");
    out[8..12].copy_from_slice(&0x0210_0000u32.to_be_bytes());
    out[12..16].copy_from_slice(b"mntr");
    out[16..20].copy_from_slice(b"RGB ");
    out[20..24].copy_from_slice(b"XYZ ");
    out[36..40].copy_from_slice(b"acsp");
    out[40..44].copy_from_slice(b"MSFT");
    out[68..72].copy_from_slice(&0x0000_F6D6u32.to_be_bytes());
    out[72..76].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    out[76..80].copy_from_slice(&0x0000_D32Du32.to_be_bytes());

    out.extend_from_slice(&(table_entries.len() as u32).to_be_bytes());
    for (sig, off, len) in table_entries {
        out.extend_from_slice(sig);
        out.extend_from_slice(&off.to_be_bytes());
        out.extend_from_slice(&len.to_be_bytes());
    }
    out.extend_from_slice(&data_buf);
    out
}

fn extract_sfnt_cff_table(otf_bytes: &[u8]) -> Option<&[u8]> {
    if otf_bytes.len() < 12 || &otf_bytes[0..4] != b"OTTO" {
        return None;
    }
    let num_tables = u16::from_be_bytes(otf_bytes[4..6].try_into().ok()?) as usize;
    if otf_bytes.len() < 12 + num_tables * 16 {
        return None;
    }
    for i in 0..num_tables {
        let rec = &otf_bytes[12 + i * 16..12 + (i + 1) * 16];
        if &rec[0..4] == b"CFF " {
            let off = u32::from_be_bytes(rec[8..12].try_into().ok()?) as usize;
            let len = u32::from_be_bytes(rec[12..16].try_into().ok()?) as usize;
            if off.checked_add(len).is_some_and(|e| e <= otf_bytes.len()) {
                return Some(&otf_bytes[off..off + len]);
            }
        }
    }
    None
}

#[inline(always)]
fn push_hex_u16(out: &mut String, v: u16) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push(HEX[((v >> 12) & 0xF) as usize] as char);
    out.push(HEX[((v >> 8) & 0xF) as usize] as char);
    out.push(HEX[((v >> 4) & 0xF) as usize] as char);
    out.push(HEX[(v & 0xF) as usize] as char);
}

// =========================================================================
// PDF/A-3b HYBRID EXPORT
// =========================================================================

struct PdfWriter {
    buf: Vec<u8>,
    offsets: Vec<usize>,
}

impl PdfWriter {
    fn new() -> Self {
        Self {
            buf: b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec(),
            offsets: Vec::new(),
        }
    }

    fn alloc_obj(&mut self) -> usize {
        self.offsets.push(0);
        self.offsets.len()
    }

    fn write_obj(&mut self, id: usize, body: &[u8]) {
        self.offsets[id - 1] = self.buf.len();
        self.buf.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        self.buf.extend_from_slice(body);
        self.buf.extend_from_slice(b"\nendobj\n");
    }

    fn write_stream_obj(
        &mut self,
        id: usize,
        dict_inner: &str,
        raw_data: &[u8],
        compress: bool,
    ) -> (usize, usize, usize) {
        let obj_offset = self.buf.len();
        self.offsets[id - 1] = obj_offset;
        let compressed;
        let (stream_bytes, filter_str) = if compress {
            compressed = compress_to_vec_zlib(raw_data, 4);
            (compressed.as_slice(), "/Filter /FlateDecode ")
        } else {
            (raw_data, "")
        };
        let header = format!(
            "{id} 0 obj\n<< {dict_inner} {filter_str}/Length {} >>\nstream\n",
            stream_bytes.len()
        );
        self.buf.extend_from_slice(header.as_bytes());
        let stream_offset = self.buf.len();
        self.buf.extend_from_slice(stream_bytes);
        self.buf.extend_from_slice(b"\nendstream\nendobj\n");
        (obj_offset, stream_offset, stream_bytes.len())
    }

    fn finish(
        mut self,
        catalog_id: usize,
        info_id: usize,
        id_hex: &str,
        tscr_tail: (usize, usize, usize, u32),
    ) -> Vec<u8> {
        let (obj_off, stm_off, stm_len, raw_crc) = tscr_tail;
        self.buf.extend_from_slice(
            format!("%TSCR_TAIL:{obj_off}:{stm_off}:{stm_len}:{raw_crc:08X}\n").as_bytes(),
        );

        let xref_offset = self.buf.len();
        let count = self.offsets.len() + 1;
        self.buf
            .extend_from_slice(format!("xref\n0 {count}\n0000000000 65535 f \n").as_bytes());
        for off in &self.offsets {
            self.buf
                .extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        self.buf.extend_from_slice(
            format!(
                "trailer\n<< /Size {count} /Root {catalog_id} 0 R /Info {info_id} 0 R /ID [<{id_hex}><{id_hex}>] >>\nstartxref\n{xref_offset}\n%%EOF\n"
            )
            .as_bytes(),
        );
        self.buf
    }
}

type FontKey = (FontFamily, bool, bool);

#[derive(Clone)]
struct PdfSpan {
    text: String,
    font_key: FontKey,
    pt: f32,
    color: u32,
}

struct PdfLine {
    spans: Vec<PdfSpan>,
    align: TextAlign,
    x_left_pt: f32,
    avail_w_pt: f32,
    y_baseline_pt: f32,
    total_w: f32,
}

struct PdfPlateBox {
    plate_idx: usize,
    page_index: usize,
    x_pt: f32,
    y_bot_pt: f32,
    y_top_pt: f32,
    w_pt: f32,
    h_pt: f32,
    wrap: ImageWrapMode,
}

#[allow(clippy::too_many_arguments)]
fn resolve_pdf_corridor(
    plate_boxes: &[PdfPlateBox],
    page_idx: &mut usize,
    cur_y_top: &mut f32,
    line_h: f32,
    ml_pt: f32,
    content_w: f32,
    mt_pt: f32,
    mb_pt: f32,
) -> (f32, f32) {
    const GUTTER_PT: f32 = 10.5;
    const MIN_CORRIDOR_PT: f32 = 90.0;

    let max_iters = plate_boxes.len() + 4;
    for _ in 0..max_iters {
        if *cur_y_top - line_h < mb_pt {
            *page_idx += 1;
            *cur_y_top = A4_H_PT - mt_pt;
        }

        let line_top = *cur_y_top;
        let line_bot = *cur_y_top - line_h;
        let mut left_edge = ml_pt;
        let mut right_edge = ml_pt + content_w;
        let mut pushed_down = false;

        for pb in plate_boxes {
            if pb.page_index != *page_idx {
                continue;
            }
            if line_bot < pb.y_top_pt - 1.5 && line_top > pb.y_bot_pt + 1.5 {
                let remaining_w = content_w - pb.w_pt - GUTTER_PT;
                match pb.wrap {
                    ImageWrapMode::BlockCenter => {
                        let clear_y = pb.y_bot_pt - 4.0;
                        if *cur_y_top > clear_y {
                            *cur_y_top = clear_y;
                            pushed_down = true;
                            break;
                        }
                    }
                    ImageWrapMode::FloatLeft => {
                        if remaining_w < MIN_CORRIDOR_PT {
                            let clear_y = pb.y_bot_pt - 4.0;
                            if *cur_y_top > clear_y {
                                *cur_y_top = clear_y;
                                pushed_down = true;
                                break;
                            }
                        } else {
                            left_edge = left_edge.max(pb.x_pt + pb.w_pt + GUTTER_PT);
                        }
                    }
                    ImageWrapMode::FloatRight => {
                        if remaining_w < MIN_CORRIDOR_PT {
                            let clear_y = pb.y_bot_pt - 4.0;
                            if *cur_y_top > clear_y {
                                *cur_y_top = clear_y;
                                pushed_down = true;
                                break;
                            }
                        } else {
                            right_edge = right_edge.min(pb.x_pt - GUTTER_PT);
                        }
                    }
                }
            }
        }

        if pushed_down {
            continue;
        }

        if right_edge - left_edge < MIN_CORRIDOR_PT {
            let mut next_y = *cur_y_top - line_h;
            for pb in plate_boxes {
                if pb.page_index == *page_idx
                    && line_bot < pb.y_top_pt - 1.5
                    && line_top > pb.y_bot_pt + 1.5
                {
                    next_y = next_y.min(pb.y_bot_pt - 4.0);
                }
            }
            *cur_y_top = next_y;
            continue;
        }

        return (left_edge, (right_edge - left_edge).max(MIN_CORRIDOR_PT));
    }

    (ml_pt, content_w)
}

pub fn export_pdf_a3b(doc: &DecodedDocument, foundry: &Foundry) -> Result<Vec<u8>, CodecError> {
    let tscr_bytes = encode_tscr(doc)?;
    let tscr_crc = crc32(&tscr_bytes);
    let font_set = FontSet { foundry };

    let (ml_mm, mr_mm, mt_mm, mb_mm) = doc.margins_mm;
    let ml_pt = ml_mm * MM_TO_PT;
    let mr_pt = mr_mm * MM_TO_PT;
    let mt_pt = mt_mm * MM_TO_PT;
    let mb_pt = mb_mm * MM_TO_PT;
    let content_w = (A4_W_PT - ml_pt - mr_pt).max(100.0);

    let pt_per_px = A4_W_PT / doc.layout_paper_w_px.unwrap_or(560.0).max(100.0);
    let bleed_pt = 3.0 * MM_TO_PT;

    let mut plate_boxes: Vec<PdfPlateBox> = Vec::with_capacity(doc.plates.len());
    for (idx, plate) in doc.plates.iter().enumerate() {
        if plate.img_w == 0 || plate.img_h == 0 || plate.pixels.len() < plate.img_w * plate.img_h
        {
            continue;
        }
        let max_sheet_w = A4_W_PT - 2.0 * bleed_pt;
        let max_sheet_h = A4_H_PT - 2.0 * bleed_pt;
        let mut w_pt = (plate.width * pt_per_px).max(24.0).min(max_sheet_w);
        let mut h_pt = w_pt * (plate.height / plate.width.max(1.0));
        if h_pt > max_sheet_h {
            h_pt = max_sheet_h;
            w_pt = h_pt * (plate.width / plate.height.max(1.0));
        }

        let x_pt = (ml_pt + plate.rel_x * pt_per_px)
            .clamp(bleed_pt, (A4_W_PT - bleed_pt - w_pt).max(bleed_pt));
        let y_top_pt = (A4_H_PT - mt_pt - plate.rel_y * pt_per_px)
            .clamp(bleed_pt + h_pt, (A4_H_PT - bleed_pt).max(bleed_pt + h_pt));
        let y_bot_pt = y_top_pt - h_pt;

        plate_boxes.push(PdfPlateBox {
            plate_idx: idx,
            page_index: plate.page_index,
            x_pt,
            y_bot_pt,
            y_top_pt,
            w_pt,
            h_pt,
            wrap: plate.wrap,
        });
    }

    let mut used_fonts: HashMap<FontKey, BTreeMap<u16, (char, u32)>> = HashMap::new();
    let mut glyph_lookup_cache: HashMap<(FontKey, char), (u16, u32)> = HashMap::with_capacity(256);

    let mut pages_lines: Vec<Vec<PdfLine>> = vec![Vec::new()];
    let mut cur_page = 0usize;
    let mut cur_y_top = A4_H_PT - mt_pt;

    let ensure_page = |pages: &mut Vec<Vec<PdfLine>>, p: usize| {
        while pages.len() <= p {
            pages.push(Vec::new());
        }
    };

    let mut p_start = 0usize;
    for raw_line in doc.buffer.text.split('\n') {
        let p_end = p_start + raw_line.len();
        let align = doc.buffer.alignment_at_offset(p_start);

        let mut para_runs: Vec<(&str, FontKey, f32, u32)> = Vec::new();
        let runs: Vec<&TextRun> = doc
            .buffer
            .runs
            .iter()
            .filter(|r| r.end > p_start && r.start < p_end)
            .collect();

        if runs.is_empty() {
            if !raw_line.is_empty() {
                para_runs.push((
                    raw_line,
                    (FontFamily::Spectral, false, false),
                    12.0,
                    0x001A_1A1A,
                ));
            }
        } else {
            for r in runs {
                let s = r.start.max(p_start);
                let e = r.end.min(p_end);
                if s < e {
                    let print_pt = (r.size_pt * 0.75).clamp(6.0, 72.0);
                    para_runs.push((
                        &doc.buffer.text[s..e],
                        (r.font_family, r.is_bold, r.is_italic),
                        print_pt,
                        r.color & 0x00FF_FFFF,
                    ));
                }
            }
        }

        if para_runs.is_empty() {
            let line_h = 18.0f32;
            let (line_x, line_w) = resolve_pdf_corridor(
                &plate_boxes,
                &mut cur_page,
                &mut cur_y_top,
                line_h,
                ml_pt,
                content_w,
                mt_pt,
                mb_pt,
            );
            let baseline = cur_y_top - line_h * 0.80;
            cur_y_top -= line_h;
            ensure_page(&mut pages_lines, cur_page);
            pages_lines[cur_page].push(PdfLine {
                spans: Vec::new(),
                align,
                x_left_pt: line_x,
                avail_w_pt: line_w,
                y_baseline_pt: baseline,
                total_w: 0.0,
            });
            p_start = p_end + 1;
            continue;
        }

        let mut cur_spans: Vec<PdfSpan> = Vec::new();
        let mut cur_w = 0.0f32;
        let mut max_pt = 12.0f32;
        let init_lh = para_runs.iter().map(|p| p.2).fold(12.0f32, f32::max) * 1.45;
        let (mut line_x, mut line_w) = resolve_pdf_corridor(
            &plate_boxes,
            &mut cur_page,
            &mut cur_y_top,
            init_lh,
            ml_pt,
            content_w,
            mt_pt,
            mb_pt,
        );

        for (seg, base_fk, pt, color) in para_runs {
            max_pt = max_pt.max(pt);
            let mut idx = 0usize;
            while idx < seg.len() {
                let rest = &seg[idx..];
                let token_len = if let Some(sp) = rest.find(' ') {
                    if sp == 0 { 1 } else { sp }
                } else {
                    rest.len()
                };
                let token = &rest[..token_len];
                idx += token_len;

                let mut tok_w = 0.0f32;
                let mut sub_start = 0usize;
                let mut active_fk = base_fk;

                for (ci, ch) in token.char_indices() {
                    let routed_family = if base_fk.0 == FontFamily::Spectral {
                        font_set.route_for_char(ch)
                    } else {
                        base_fk.0
                    };
                    let fk = (routed_family, base_fk.1, base_fk.2);
                    if ci == 0 {
                        active_fk = fk;
                    } else if fk != active_fk {
                        let part = &token[sub_start..ci];
                        if !part.is_empty() {
                            if cur_w + tok_w > line_w && !cur_spans.is_empty() {
                                let lh = max_pt * 1.45;
                                let baseline = cur_y_top - lh * 0.80;
                                cur_y_top -= lh;
                                ensure_page(&mut pages_lines, cur_page);
                                pages_lines[cur_page].push(PdfLine {
                                    spans: std::mem::take(&mut cur_spans),
                                    align,
                                    x_left_pt: line_x,
                                    avail_w_pt: line_w,
                                    y_baseline_pt: baseline,
                                    total_w: cur_w,
                                });
                                cur_w = 0.0;
                                (line_x, line_w) = resolve_pdf_corridor(
                                    &plate_boxes,
                                    &mut cur_page,
                                    &mut cur_y_top,
                                    lh,
                                    ml_pt,
                                    content_w,
                                    mt_pt,
                                    mb_pt,
                                );
                            }
                            cur_spans.push(PdfSpan {
                                text: part.to_string(),
                                font_key: active_fk,
                                pt,
                                color,
                            });
                            cur_w += tok_w;
                            tok_w = 0.0;
                        }
                        active_fk = fk;
                        sub_start = ci;
                    }

                    let (gid, adv_1000) = *glyph_lookup_cache.entry((fk, ch)).or_insert_with(|| {
                        let (face, _, _) = font_set.resolve(fk.0, fk.1, fk.2);
                        let g = face.lookup_glyph_index(ch);
                        let a = face.metrics(ch, 1000.0).advance_width.round().max(0.0) as u32;
                        (g, a)
                    });
                    used_fonts.entry(fk).or_default().insert(gid, (ch, adv_1000));
                    tok_w += (adv_1000 as f32 / 1000.0) * pt;
                }

                let tail = &token[sub_start..];
                if !tail.is_empty() {
                    if cur_w + tok_w > line_w && !cur_spans.is_empty() && tail != " " {
                        let lh = max_pt * 1.45;
                        let baseline = cur_y_top - lh * 0.80;
                        cur_y_top -= lh;
                        ensure_page(&mut pages_lines, cur_page);
                        pages_lines[cur_page].push(PdfLine {
                            spans: std::mem::take(&mut cur_spans),
                            align,
                            x_left_pt: line_x,
                            avail_w_pt: line_w,
                            y_baseline_pt: baseline,
                            total_w: cur_w,
                        });
                        cur_w = 0.0;
                        (line_x, line_w) = resolve_pdf_corridor(
                            &plate_boxes,
                            &mut cur_page,
                            &mut cur_y_top,
                            lh,
                            ml_pt,
                            content_w,
                            mt_pt,
                            mb_pt,
                        );
                    }
                    cur_spans.push(PdfSpan {
                        text: tail.to_string(),
                        font_key: active_fk,
                        pt,
                        color,
                    });
                    cur_w += tok_w;
                }
            }
        }

        if !cur_spans.is_empty() {
            let lh = max_pt * 1.45;
            let (fx, fw) = resolve_pdf_corridor(
                &plate_boxes,
                &mut cur_page,
                &mut cur_y_top,
                lh,
                ml_pt,
                content_w,
                mt_pt,
                mb_pt,
            );
            let baseline = cur_y_top - lh * 0.80;
            cur_y_top -= lh;
            ensure_page(&mut pages_lines, cur_page);
            pages_lines[cur_page].push(PdfLine {
                spans: cur_spans,
                align,
                x_left_pt: fx,
                avail_w_pt: fw,
                y_baseline_pt: baseline,
                total_w: cur_w,
            });
        }

        p_start = p_end + 1;
    }

    if used_fonts.is_empty() {
        let fk = (FontFamily::Spectral, false, false);
        let (face, _, _) = font_set.resolve(fk.0, fk.1, fk.2);
        let gid = face.lookup_glyph_index(' ');
        let adv = face.metrics(' ', 1000.0).advance_width.round() as u32;
        glyph_lookup_cache.insert((fk, ' '), (gid, adv));
        used_fonts.entry(fk).or_default().insert(gid, (' ', adv));
    }

    let max_plate_page = plate_boxes.iter().map(|p| p.page_index).max().unwrap_or(0);
    ensure_page(&mut pages_lines, max_plate_page);

    let mut w = PdfWriter::new();
    let catalog_id = w.alloc_obj();
    let pages_id = w.alloc_obj();
    let info_id = w.alloc_obj();
    let xmp_id = w.alloc_obj();
    let icc_id = w.alloc_obj();
    let oi_id = w.alloc_obj();
    let filespec_id = w.alloc_obj();
    let ef_stream_id = w.alloc_obj();

    // 1. Write sRGB ICC Profile & OutputIntent
    let icc_bytes = build_minimal_srgb_icc();
    w.write_stream_obj(icc_id, "/N 3 /Alternate /DeviceRGB", &icc_bytes, true);
    w.write_obj(
        oi_id,
        format!(
            "<< /Type /OutputIntent /S /GTS_PDFA1 /OutputConditionIdentifier (sRGB IEC61966-2.1) /RegistryName (http://www.color.org) /Info (sRGB IEC61966-2.1) /DestOutputProfile {icc_id} 0 R >>"
        )
        .as_bytes(),
    );

    // 2. Write Filespec referencing the tail-mounted EmbeddedFile object
    w.write_obj(
        filespec_id,
        format!(
            "<< /Type /Filespec /F (codex.tscr) /UF (codex.tscr) /AFRelationship /Source /Desc (The Scribe Lossless Codex) /EF << /F {ef_stream_id} 0 R /UF {ef_stream_id} 0 R >> >>"
        )
        .as_bytes(),
    );

    // 3. Write Embedded Unicode Type0 Fonts
    let mut font_res_map: HashMap<FontKey, (String, usize)> = HashMap::new();
    let mut font_idx = 1usize;
    for (fk, glyph_map) in &used_fonts {
        let alias = format!("F{font_idx}");
        font_idx += 1;

        let type0_id = w.alloc_obj();
        let cid_id = w.alloc_obj();
        let desc_id = w.alloc_obj();
        let fontfile_id = w.alloc_obj();
        let tounicode_id = w.alloc_obj();

        let (raw_bytes, ps_name) = Foundry::raw_bytes(fk.0, fk.1, fk.2);
        let (face, _, _) = font_set.resolve(fk.0, fk.1, fk.2);
        let line_m = face.horizontal_line_metrics(1000.0);
        let ascent = line_m.map(|m| m.ascent.round() as i32).unwrap_or(800);
        let descent = line_m.map(|m| m.descent.round() as i32).unwrap_or(-200);

        let (cid_subtype, ff_key) = if let Some(cff) = extract_sfnt_cff_table(raw_bytes) {
            w.write_stream_obj(fontfile_id, "/Subtype /CIDFontType0C", cff, true);
            ("CIDFontType0", format!("/FontFile3 {fontfile_id} 0 R"))
        } else {
            w.write_stream_obj(
                fontfile_id,
                &format!("/Length1 {}", raw_bytes.len()),
                raw_bytes,
                true,
            );
            ("CIDFontType2", format!("/FontFile2 {fontfile_id} 0 R"))
        };

        let flags = if fk.0.is_monospace() { 33 } else { 32 };
        w.write_obj(
            desc_id,
            format!(
                "<< /Type /FontDescriptor /FontName /{ps_name} /Flags {flags} /FontBBox [-250 {descent} 1200 {ascent}] /ItalicAngle {} /Ascent {ascent} /Descent {descent} /CapHeight {ascent} /StemV 80 {ff_key} >>",
                if fk.2 { -12 } else { 0 }
            )
            .as_bytes(),
        );

        let mut w_arr = String::from("[");
        for (gid, &(_, adv)) in glyph_map {
            let _ = write!(w_arr, " {gid} [{adv}]");
        }
        w_arr.push_str(" ]");

        let cid_map = if cid_subtype == "CIDFontType2" {
            " /CIDToGIDMap /Identity"
        } else {
            ""
        };
        w.write_obj(
            cid_id,
            format!(
                "<< /Type /Font /Subtype /{cid_subtype} /BaseFont /{ps_name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {desc_id} 0 R /DW 600 /W {w_arr}{cid_map} >>"
            )
            .as_bytes(),
        );

        let mut cmap = String::from(
            "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
             /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
             /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
             1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
        );
        let pairs: Vec<(u16, char)> = glyph_map.iter().map(|(&g, &(ch, _))| (g, ch)).collect();
        for chunk in pairs.chunks(100) {
            let _ = writeln!(cmap, "{} beginbfchar", chunk.len());
            for &(gid, ch) in chunk {
                let mut u16_buf = [0u16; 2];
                let encoded = ch.encode_utf16(&mut u16_buf);
                if encoded.len() == 1 {
                    let _ = writeln!(cmap, "<{gid:04X}> <{:04X}>", encoded[0]);
                } else {
                    let _ = writeln!(cmap, "<{gid:04X}> <{:04X}{:04X}>", encoded[0], encoded[1]);
                }
            }
            cmap.push_str("endbfchar\n");
        }
        cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
        w.write_stream_obj(tounicode_id, "", cmap.as_bytes(), true);

        w.write_obj(
            type0_id,
            format!(
                "<< /Type /Font /Subtype /Type0 /BaseFont /{ps_name} /Encoding /Identity-H /DescendantFonts [{cid_id} 0 R] /ToUnicode {tounicode_id} 0 R >>"
            )
            .as_bytes(),
        );

        font_res_map.insert(*fk, (alias, type0_id));
    }

    // 4. Write Embedded Image XObjects keyed by plate index
    let mut plate_objs: HashMap<usize, (String, usize)> = HashMap::new();
    for pb in &plate_boxes {
        let plate = &doc.plates[pb.plate_idx];
        let pw = plate.img_w;
        let ph = plate.img_h;
        let px_count = pw * ph;
        let mut rgb = Vec::with_capacity(px_count * 3);
        let mut alpha = Vec::with_capacity(px_count);
        let mut has_alpha = false;
        for &p in &plate.pixels[..px_count] {
            let a = ((p >> 24) & 0xFF) as u8;
            if a < 255 {
                has_alpha = true;
            }
            rgb.push(((p >> 16) & 0xFF) as u8);
            rgb.push(((p >> 8) & 0xFF) as u8);
            rgb.push((p & 0xFF) as u8);
            alpha.push(a);
        }

        let img_id = w.alloc_obj();
        let smask_clause = if has_alpha {
            let smask_id = w.alloc_obj();
            w.write_stream_obj(
                smask_id,
                &format!(
                    "/Type /XObject /Subtype /Image /Width {pw} /Height {ph} /ColorSpace /DeviceGray /BitsPerComponent 8"
                ),
                &alpha,
                true,
            );
            format!(" /SMask {smask_id} 0 R")
        } else {
            String::new()
        };

        let mut jpeg_buf = Vec::new();
        let use_dct = px_count > DCT_PLATE_PIXEL_THRESHOLD
            && JpegEncoder::new_with_quality(&mut jpeg_buf, 92)
                .encode(&rgb, pw as u32, ph as u32, ExtendedColorType::Rgb8)
                .is_ok()
            && !jpeg_buf.is_empty();

        if use_dct {
            w.write_stream_obj(
                img_id,
                &format!(
                    "/Type /XObject /Subtype /Image /Width {pw} /Height {ph} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode{smask_clause}"
                ),
                &jpeg_buf,
                false,
            );
        } else {
            w.write_stream_obj(
                img_id,
                &format!(
                    "/Type /XObject /Subtype /Image /Width {pw} /Height {ph} /ColorSpace /DeviceRGB /BitsPerComponent 8{smask_clause}"
                ),
                &rgb,
                true,
            );
        }
        plate_objs.insert(pb.plate_idx, (format!("Im{}", pb.plate_idx + 1), img_id));
    }

    // 5. Write Pages & Content Streams
    let mut page_ids = Vec::with_capacity(pages_lines.len());
    let mut font_res_str = String::from("<< ");
    for (_, (alias, obj_id)) in &font_res_map {
        let _ = write!(font_res_str, "/{alias} {obj_id} 0 R ");
    }
    font_res_str.push_str(">>");

    for (page_idx, lines) in pages_lines.iter().enumerate() {
        let page_id = w.alloc_obj();
        let content_id = w.alloc_obj();
        page_ids.push(page_id);

        let mut stream = String::new();
        let mut xobj_res = String::from("<< ");

        for pb in &plate_boxes {
            if pb.page_index != page_idx {
                continue;
            }
            if let Some((im_name, im_id)) = plate_objs.get(&pb.plate_idx) {
                let _ = write!(xobj_res, "/{im_name} {im_id} 0 R ");
                let _ = writeln!(
                    stream,
                    "q {:.2} 0 0 {:.2} {:.2} {:.2} cm /{im_name} Do Q",
                    pb.w_pt, pb.h_pt, pb.x_pt, pb.y_bot_pt
                );
            }
        }
        xobj_res.push_str(">>");

        stream.push_str("BT\n");
        for line in lines {
            if line.spans.is_empty() {
                continue;
            }
            let x_start = match line.align {
                TextAlign::Left | TextAlign::Justify => line.x_left_pt,
                TextAlign::Center => {
                    line.x_left_pt + ((line.avail_w_pt - line.total_w) * 0.5).max(0.0)
                }
                TextAlign::Right => line.x_left_pt + (line.avail_w_pt - line.total_w).max(0.0),
            };
            let _ = writeln!(stream, "1 0 0 1 {x_start:.2} {:.2} Tm", line.y_baseline_pt);
            for span in &line.spans {
                let (alias, _) = &font_res_map[&span.font_key];
                let r = ((span.color >> 16) & 0xFF) as f32 / 255.0;
                let g = ((span.color >> 8) & 0xFF) as f32 / 255.0;
                let b = (span.color & 0xFF) as f32 / 255.0;
                let _ = write!(stream, "/{alias} {:.2} Tf {r:.3} {g:.3} {b:.3} rg <", span.pt);
                for ch in span.text.chars() {
                    let gid = glyph_lookup_cache
                        .get(&(span.font_key, ch))
                        .map(|&(g, _)| g)
                        .unwrap_or_else(|| {
                            let (face, _, _) =
                                font_set.resolve(span.font_key.0, span.font_key.1, span.font_key.2);
                            face.lookup_glyph_index(ch)
                        });
                    push_hex_u16(&mut stream, gid);
                }
                stream.push_str("> Tj\n");
            }
        }
        stream.push_str("ET\n");

        w.write_stream_obj(content_id, "", stream.as_bytes(), true);
        w.write_obj(
            page_id,
            format!(
                "<< /Type /Page /Parent {pages_id} 0 R /MediaBox [0 0 {A4_W_PT:.2} {A4_H_PT:.2}] /Resources << /Font {font_res_str} /XObject {xobj_res} >> /Contents {content_id} 0 R >>"
            )
            .as_bytes(),
        );
    }

    let kids_str: String = page_ids.iter().map(|id| format!("{id} 0 R ")).collect();
    w.write_obj(
        pages_id,
        format!("<< /Type /Pages /Kids [ {kids_str}] /Count {} >>", page_ids.len()).as_bytes(),
    );

    // 6. Info + XMP PDF/A-3b Metadata + Catalog
    let esc_title = escape_xml(&doc.title);
    w.write_obj(
        info_id,
        format!(
            "<< /Title ({}) /Producer (The Scribe 2098 Pure-Rust PDF/A-3b) /Creator (ENMEICORP The Scribe) >>",
            doc.title.replace(['(', ')', '\\'], "_")
        )
        .as_bytes(),
    );

    let xmp = format!(
        "<?xpacket begin=\"\u{FEFF}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\
<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\
<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
<rdf:Description rdf:about=\"\" xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\">\
<pdfaid:part>3</pdfaid:part><pdfaid:conformance>B</pdfaid:conformance>\
</rdf:Description>\
<rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\
<dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">{esc_title}</rdf:li></rdf:Alt></dc:title>\
</rdf:Description>\
<rdf:Description rdf:about=\"\" xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\">\
<pdf:Producer>The Scribe 2098 Pure-Rust PDF/A-3b</pdf:Producer>\
</rdf:Description>\
</rdf:RDF></x:xmpmeta>\
<?xpacket end=\"w\"?>"
    );
    w.write_stream_obj(xmp_id, "/Type /Metadata /Subtype /XML", xmp.as_bytes(), false);

    w.write_obj(
        catalog_id,
        format!(
            "<< /Type /Catalog /Pages {pages_id} 0 R /Metadata {xmp_id} 0 R /OutputIntents [{oi_id} 0 R] /AF [{filespec_id} 0 R] /Names << /EmbeddedFiles << /Names [(codex.tscr) {filespec_id} 0 R] >> >> >>"
        )
        .as_bytes(),
    );

    // 7. Write Hybrid /AF .tscr EmbeddedFile at the tail right before `xref`
    let tail_span = w.write_stream_obj(
        ef_stream_id,
        &format!(
            "/Type /EmbeddedFile /Subtype /application#2Foctet-stream /Params << /Size {} /ModDate (D:20261114000000Z) >>",
            tscr_bytes.len()
        ),
        &tscr_bytes,
        true,
    );

    let c2 = crc32(doc.title.as_bytes());
    let id_hex = format!(
        "{tscr_crc:08X}{c2:08X}{:08X}{:08X}",
        tscr_crc ^ 0xA55A_5AA5,
        c2 ^ 0x5AA5_A55A
    );
    Ok(w.finish(
        catalog_id,
        info_id,
        &id_hex,
        (tail_span.0, tail_span.1, tail_span.2, tscr_crc),
    ))
}

// =========================================================================
// GUARD-TAIL SCRIBE-ONLY PDF READER (< 1 ms, ZERO FOREIGN PARSING)
// =========================================================================

fn parse_tscr_tail_marker(tail: &[u8]) -> Option<(usize, usize, usize, u32)> {
    const TAG: &[u8] = b"%TSCR_TAIL:";
    let pos = tail.windows(TAG.len()).rposition(|w| w == TAG)?;
    let after = &tail[pos + TAG.len()..];
    let line_end = after
        .iter()
        .position(|&b| b == b'\n' || b == b'\r')
        .unwrap_or(after.len());
    let line = std::str::from_utf8(&after[..line_end]).ok()?;
    let mut parts = line.split(':');
    let obj_off = parts.next()?.parse::<usize>().ok()?;
    let stm_off = parts.next()?.parse::<usize>().ok()?;
    let stm_len = parts.next()?.parse::<usize>().ok()?;
    let raw_crc = u32::from_str_radix(parts.next()?, 16).ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((obj_off, stm_off, stm_len, raw_crc))
}

fn decode_tail_tscr_stream(
    mut title: String,
    stream_bytes: &[u8],
    expected_crc: u32,
) -> Result<DecodedDocument, CodecError> {
    let inflated = decompress_to_vec_zlib_with_limit(stream_bytes, MAX_CODEC_BYTES)
        .map_err(|_| CodecError::Pdf(FOREIGN_PDF_ERR))?;
    if !inflated.starts_with(TSCR_MAGIC) || crc32(&inflated) != expected_crc {
        return Err(CodecError::Pdf(FOREIGN_PDF_ERR));
    }
    let mut doc = decode_tscr(&inflated)?;
    if doc.title.is_empty() && !title.is_empty() {
        doc.title = std::mem::take(&mut title);
    }
    Ok(doc)
}

/// Zero-bloat file-handle Guard-Tail PDF opener: inspects only the header + last 4 KiB
/// so foreign PDFs of any size (even GiBs) are rejected in < 1 ms without reading into RAM.
pub fn import_pdf_from_path(title: String, path: &Path) -> Result<DecodedDocument, CodecError> {
    let mut file = File::open(path)?;
    let file_len_u64 = file.metadata()?.len();
    if file_len_u64 < 16 {
        return Err(CodecError::Pdf("Missing %PDF- header"));
    }

    let mut head = [0u8; 8];
    file.read_exact(&mut head)?;
    if !head.starts_with(b"%PDF-") {
        return Err(CodecError::Pdf("Missing %PDF- header"));
    }

    let tail_len = (file_len_u64 as usize).min(TAIL_SCAN_BYTES);
    file.seek(SeekFrom::End(-(tail_len as i64)))?;
    let mut tail_buf = [0u8; TAIL_SCAN_BYTES];
    file.read_exact(&mut tail_buf[..tail_len])?;

    let (obj_off, stm_off, stm_len, expected_crc) =
        parse_tscr_tail_marker(&tail_buf[..tail_len]).ok_or(CodecError::Pdf(FOREIGN_PDF_ERR))?;

    if stm_len == 0
        || stm_len > MAX_CODEC_BYTES
        || stm_off < obj_off
        || (stm_off as u64)
            .checked_add(stm_len as u64)
            .is_none_or(|end| end > file_len_u64)
    {
        return Err(CodecError::Pdf(FOREIGN_PDF_ERR));
    }

    let hdr_probe_len = (stm_off - obj_off).min(512);
    if hdr_probe_len < 16 {
        return Err(CodecError::Pdf(FOREIGN_PDF_ERR));
    }
    file.seek(SeekFrom::Start(obj_off as u64))?;
    let mut hdr_probe = [0u8; 512];
    file.read_exact(&mut hdr_probe[..hdr_probe_len])?;
    if !hdr_probe[..hdr_probe_len]
        .windows(13)
        .any(|w| w == b"/EmbeddedFile")
    {
        return Err(CodecError::Pdf(FOREIGN_PDF_ERR));
    }

    file.seek(SeekFrom::Start(stm_off as u64))?;
    let mut stream_bytes = vec![0u8; stm_len];
    file.read_exact(&mut stream_bytes)?;
    decode_tail_tscr_stream(title, &stream_bytes, expected_crc)
}

/// In-memory Guard-Tail PDF opener (only inspects header + last 4 KiB + bounded `/AF` stream).
pub fn import_pdf(title: String, bytes: &[u8]) -> Result<DecodedDocument, CodecError> {
    if bytes.len() < 16 || !bytes.starts_with(b"%PDF-") {
        return Err(CodecError::Pdf("Missing %PDF- header"));
    }

    let tail_start = bytes.len().saturating_sub(TAIL_SCAN_BYTES);
    let (obj_off, stm_off, stm_len, expected_crc) =
        parse_tscr_tail_marker(&bytes[tail_start..]).ok_or(CodecError::Pdf(FOREIGN_PDF_ERR))?;

    if stm_len == 0
        || stm_len > MAX_CODEC_BYTES
        || stm_off < obj_off
        || stm_off.checked_add(stm_len).is_none_or(|end| end > bytes.len())
    {
        return Err(CodecError::Pdf(FOREIGN_PDF_ERR));
    }

    let hdr_probe_end = (obj_off + 512).min(stm_off);
    if !bytes[obj_off..hdr_probe_end]
        .windows(13)
        .any(|w| w == b"/EmbeddedFile")
    {
        return Err(CodecError::Pdf(FOREIGN_PDF_ERR));
    }

    decode_tail_tscr_stream(title, &bytes[stm_off..stm_off + stm_len], expected_crc)
}
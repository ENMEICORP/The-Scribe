//! Pure-Rust Bidirectional OOXML `.docx` Codec (over `zip.rs` + `xml.rs` + `image`)

use super::xml::{XmlEvent, attr_val, escape_xml, local_name, parse_xml};
use super::zip::{ZipArchive, ZipWriter};
use super::{
    CodecError, DecodedDocument, MAX_CODEC_BYTES, decode_plate_image, encode_plate_png,
    font_office_name, parse_font_name,
};
use crate::nodes::editor::desk::TextAlign;
use crate::nodes::editor::richtext::{
    AttributedBuffer, EmbeddedPlate, FontFamily, ImageWrapMode, TextRun,
};
use crate::nodes::editor::session::{DocFormat, MarginProfile};
use std::collections::HashMap;

const TWIPS_PER_MM: f32 = 56.692913;
const EMU_PER_MM: f32 = 36_000.0;

pub fn export_docx(doc: &DecodedDocument) -> Result<Vec<u8>, CodecError> {
    let mut zw = ZipWriter::new();

    let paper_w_px = doc.layout_paper_w_px.unwrap_or(560.0).max(100.0);
    let px_per_mm = paper_w_px / 210.0;
    let emu_per_px = EMU_PER_MM / px_per_mm;
    let (ml, mr, mt, mb) = doc.margins_mm;
    let content_w_px = ((210.0 - ml - mr).max(30.0)) * px_per_mm;
    let content_h_px = ((297.0 - mt - mb).max(30.0)) * px_per_mm;
    let max_plate_emu = (204.0 * EMU_PER_MM) as u64;

    let mut sorted_indices: Vec<usize> = (0..doc.plates.len()).collect();
    sorted_indices.sort_by(|&a, &b| {
        let pa = &doc.plates[a];
        let pb = &doc.plates[b];
        pa.page_index
            .cmp(&pb.page_index)
            .then_with(|| pa.rel_y.total_cmp(&pb.rel_y))
            .then_with(|| pa.rel_x.total_cmp(&pb.rel_x))
    });

    struct MediaItem {
        rid: String,
        fname: String,
        png: Vec<u8>,
        cx: u64,
        cy: u64,
        page_index: usize,
        rel_y: f32,
        height_px: f32,
        jc_val: &'static str,
    }

    let mut media_entries: Vec<MediaItem> = Vec::new();
    for (seq, &orig_idx) in sorted_indices.iter().enumerate() {
        let plate = &doc.plates[orig_idx];
        let png = encode_plate_png(&plate.pixels, plate.img_w, plate.img_h)?;
        let fname = format!("plate_{}.png", seq + 1);
        let rid = format!("rId{}", seq + 1);
        let cx = (plate.width * emu_per_px)
            .round()
            .clamp(EMU_PER_MM, max_plate_emu as f32) as u64;
        let cy = (plate.height * emu_per_px).round().max(EMU_PER_MM) as u64;
        let jc_val = match plate.wrap {
            ImageWrapMode::FloatLeft => "left",
            ImageWrapMode::BlockCenter => "center",
            ImageWrapMode::FloatRight => "right",
        };
        media_entries.push(MediaItem {
            rid,
            fname,
            png,
            cx,
            cy,
            page_index: plate.page_index,
            rel_y: plate.rel_y,
            height_px: plate.height,
            jc_val,
        });
    }

    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Default Extension=\"png\" ContentType=\"image/png\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
</Types>";
    zw.add_deflated("[Content_Types].xml", content_types.as_bytes());

    let root_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/>\
</Relationships>";
    zw.add_deflated("_rels/.rels", root_rels.as_bytes());

    let mut doc_rels = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    );
    for item in &media_entries {
        doc_rels.push_str(&format!(
            "<Relationship Id=\"{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/{}\"/>",
            item.rid, item.fname
        ));
    }
    doc_rels.push_str("</Relationships>");
    zw.add_deflated("word/_rels/document.xml.rels", doc_rels.as_bytes());

    for item in &media_entries {
        zw.add_stored(&format!("word/media/{}", item.fname), &item.png);
    }

    let mut wxml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\" \
xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><w:body>",
    );

    let emit_plate_xml = |out: &mut String, idx: usize, item: &MediaItem| {
        let docpr_id = idx + 1;
        out.push_str(&format!(
            "<w:p><w:pPr><w:jc w:val=\"{}\"/></w:pPr><w:r><w:drawing>\
<wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
<wp:extent cx=\"{}\" cy=\"{}\"/>\
<wp:docPr id=\"{docpr_id}\" name=\"{}\"/>\
<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
<pic:pic><pic:nvPicPr><pic:cNvPr id=\"{docpr_id}\" name=\"{}\"/><pic:cNvPicPr/></pic:nvPicPr>\
<pic:blipFill><a:blip r:embed=\"{}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
<pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>\
<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>\
</a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>",
            item.jc_val, item.cx, item.cy, item.fname, item.fname, item.rid, item.cx, item.cy
        ));
    };

    let text = &doc.buffer.text;
    let mut next_media = 0usize;
    let mut cur_page = 0usize;
    let mut cur_y_px = 0.0f32;
    let mut p_start = 0usize;

    for raw_line in text.split('\n') {
        let p_end = p_start + raw_line.len();
        let align = doc.buffer.alignment_at_offset(p_start);
        let jc_val = match align {
            TextAlign::Left => "left",
            TextAlign::Center => "center",
            TextAlign::Right => "right",
            TextAlign::Justify => "both",
        };

        let runs: Vec<&TextRun> = doc
            .buffer
            .runs
            .iter()
            .filter(|r| r.end > p_start && r.start < p_end)
            .collect();

        let max_pt = runs.iter().map(|r| r.size_pt).fold(16.0f32, f32::max);
        let line_h_px = max_pt * 1.5;

        while next_media < media_entries.len() {
            let m = &media_entries[next_media];
            if m.page_index < cur_page
                || (m.page_index == cur_page && m.rel_y <= cur_y_px + line_h_px * 0.5)
            {
                emit_plate_xml(&mut wxml, next_media, m);
                if m.page_index == cur_page {
                    cur_y_px = cur_y_px.max(m.rel_y + m.height_px + 4.0);
                } else {
                    cur_page = m.page_index;
                    cur_y_px = m.rel_y + m.height_px + 4.0;
                }
                while cur_y_px > content_h_px {
                    cur_page += 1;
                    cur_y_px -= content_h_px;
                }
                next_media += 1;
            } else {
                break;
            }
        }

        wxml.push_str(&format!("<w:p><w:pPr><w:jc w:val=\"{jc_val}\"/></w:pPr>"));
        if runs.is_empty() {
            if !raw_line.is_empty() {
                wxml.push_str("<w:r><w:t xml:space=\"preserve\">");
                wxml.push_str(&escape_xml(raw_line));
                wxml.push_str("</w:t></w:r>");
            }
        } else {
            for r in runs {
                let s = r.start.max(p_start);
                let e = r.end.min(p_end);
                if s >= e {
                    continue;
                }
                let seg = &text[s..e];
                let fname = font_office_name(r.font_family);
                let half_pt = (r.size_pt * 2.0).round() as u32;
                let rgb = r.color & 0x00FF_FFFF;
                wxml.push_str("<w:r><w:rPr>");
                wxml.push_str(&format!(
                    "<w:rFonts w:ascii=\"{fname}\" w:hAnsi=\"{fname}\" w:cs=\"{fname}\"/>"
                ));
                if r.is_bold {
                    wxml.push_str("<w:b/>");
                }
                if r.is_italic {
                    wxml.push_str("<w:i/>");
                }
                wxml.push_str(&format!("<w:color w:val=\"{rgb:06X}\"/>"));
                wxml.push_str(&format!(
                    "<w:sz w:val=\"{half_pt}\"/><w:szCs w:val=\"{half_pt}\"/>"
                ));
                wxml.push_str("</w:rPr><w:t xml:space=\"preserve\">");
                wxml.push_str(&escape_xml(seg));
                wxml.push_str("</w:t></w:r>");
            }
        }
        wxml.push_str("</w:p>");

        let est_text_w = raw_line.chars().count() as f32 * (max_pt * 0.52);
        let wrapped_lines = (est_text_w / content_w_px).ceil().max(1.0);
        cur_y_px += wrapped_lines * line_h_px;
        while cur_y_px > content_h_px {
            cur_page += 1;
            cur_y_px -= content_h_px;
        }

        p_start = p_end + 1;
    }

    while next_media < media_entries.len() {
        emit_plate_xml(&mut wxml, next_media, &media_entries[next_media]);
        next_media += 1;
    }

    let (ml, mr, mt, mb) = doc.margins_mm;
    let m_left = (ml * TWIPS_PER_MM).round() as u32;
    let m_right = (mr * TWIPS_PER_MM).round() as u32;
    let m_top = (mt * TWIPS_PER_MM).round() as u32;
    let m_bottom = (mb * TWIPS_PER_MM).round() as u32;

    wxml.push_str(&format!(
        "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
<w:pgMar w:top=\"{m_top}\" w:right=\"{m_right}\" w:bottom=\"{m_bottom}\" w:left=\"{m_left}\"/></w:sectPr>\
</w:body></w:document>"
    ));

    zw.add_deflated("word/document.xml", wxml.as_bytes());
    Ok(zw.finish())
}

pub fn import_docx(title: String, bytes: &[u8]) -> Result<DecodedDocument, CodecError> {
    let zip = ZipArchive::parse(bytes)?;

    let mut rels_map: HashMap<String, String> = HashMap::new();
    if let Ok(rels_bytes) = zip.read_entry("word/_rels/document.xml.rels", 2 * 1024 * 1024) {
        let rels_str = String::from_utf8_lossy(&rels_bytes);
        if let Ok(events) = parse_xml(&rels_str) {
            for ev in events {
                if let XmlEvent::Start { name, attrs } | XmlEvent::Empty { name, attrs } = ev {
                    if local_name(&name) == "Relationship" {
                        if let (Some(id), Some(target)) =
                            (attr_val(&attrs, "Id"), attr_val(&attrs, "Target"))
                        {
                            let full_target = if target.starts_with('/') {
                                target.trim_start_matches('/').to_string()
                            } else if target.starts_with("word/") {
                                target.to_string()
                            } else {
                                format!("word/{target}")
                            };
                            rels_map.insert(id.to_string(), full_target);
                        }
                    }
                }
            }
        }
    }

    let doc_bytes = zip.read_entry("word/document.xml", MAX_CODEC_BYTES)?;
    let doc_str = String::from_utf8(doc_bytes)
        .map_err(|_| CodecError::Xml("word/document.xml is not valid UTF-8"))?;
    let events = parse_xml(&doc_str)?;

    let mut text = String::new();
    let mut runs = Vec::new();
    let mut aligns = vec![(0usize, TextAlign::Left)];
    let mut plates = Vec::new();
    let mut margins_mm = MarginProfile::IsoWriting.default_mm();

    let mut in_p = false;
    let mut in_r = false;
    let mut in_rpr = false;
    let mut in_t = false;
    let mut p_has_bullet = false;
    let mut p_align = TextAlign::Left;
    let mut p_heading_pt: Option<f32> = None;
    let mut p_start_off = 0usize;

    let mut r_font = FontFamily::Spectral;
    let mut r_size = 16.0f32;
    let mut r_color = 0x001A1A1Au32;
    let mut r_bold = false;
    let mut r_italic = false;
    let mut next_plate_id = 1u64;

    for ev in events {
        match ev {
            XmlEvent::Start { name, attrs } | XmlEvent::Empty { name, attrs } => {
                let loc = local_name(&name);
                match loc {
                    "p" => {
                        if !text.is_empty() && !text.ends_with('\n') {
                            text.push('\n');
                        }
                        in_p = true;
                        p_has_bullet = false;
                        p_align = TextAlign::Left;
                        p_heading_pt = None;
                        p_start_off = text.len();
                    }
                    "pStyle" if in_p => {
                        if let Some(val) =
                            attr_val(&attrs, "w:val").or_else(|| attr_val(&attrs, "val"))
                        {
                            let low = val.to_ascii_lowercase();
                            if low.contains("heading1") || low == "title" {
                                p_heading_pt = Some(24.0);
                            } else if low.contains("heading2") {
                                p_heading_pt = Some(20.0);
                            } else if low.contains("heading3") {
                                p_heading_pt = Some(18.0);
                            }
                        }
                    }
                    "numPr" if in_p => {
                        p_has_bullet = true;
                    }
                    "jc" if in_p => {
                        if let Some(val) =
                            attr_val(&attrs, "w:val").or_else(|| attr_val(&attrs, "val"))
                        {
                            p_align = match val {
                                "center" => TextAlign::Center,
                                "right" => TextAlign::Right,
                                "both" | "distribute" => TextAlign::Justify,
                                _ => TextAlign::Left,
                            };
                        }
                    }
                    "r" => {
                        if p_has_bullet && text.len() == p_start_off {
                            let bs = text.len();
                            text.push_str("• ");
                            runs.push(TextRun {
                                start: bs,
                                end: text.len(),
                                font_family: FontFamily::Spectral,
                                size_pt: 16.0,
                                color: 0x001A1A1A,
                                is_bold: false,
                                is_italic: false,
                            });
                            p_has_bullet = false;
                        }
                        in_r = true;
                        r_font = FontFamily::Spectral;
                        r_size = p_heading_pt.unwrap_or(16.0);
                        r_color = 0x001A1A1A;
                        r_bold = p_heading_pt.is_some();
                        r_italic = false;
                    }
                    "rPr" if in_r => in_rpr = true,
                    "b" if in_rpr => {
                        let val = attr_val(&attrs, "w:val").or_else(|| attr_val(&attrs, "val"));
                        r_bold = val != Some("0") && val != Some("false");
                    }
                    "i" if in_rpr => {
                        let val = attr_val(&attrs, "w:val").or_else(|| attr_val(&attrs, "val"));
                        r_italic = val != Some("0") && val != Some("false");
                    }
                    "sz" if in_rpr => {
                        if let Some(val) =
                            attr_val(&attrs, "w:val").or_else(|| attr_val(&attrs, "val"))
                        {
                            if let Ok(hp) = val.parse::<f32>() {
                                r_size = (hp * 0.5).clamp(8.0, 72.0);
                            }
                        }
                    }
                    "color" if in_rpr => {
                        if let Some(val) =
                            attr_val(&attrs, "w:val").or_else(|| attr_val(&attrs, "val"))
                        {
                            if let Ok(rgb) = u32::from_str_radix(val, 16) {
                                r_color = rgb & 0x00FF_FFFF;
                            }
                        }
                    }
                    "rFonts" if in_rpr => {
                        if let Some(fname) = attr_val(&attrs, "w:ascii")
                            .or_else(|| attr_val(&attrs, "w:hAnsi"))
                            .or_else(|| attr_val(&attrs, "ascii"))
                        {
                            r_font = parse_font_name(fname);
                        }
                    }
                    "t" | "delText" if in_r => in_t = true,
                    "br" if in_r => {
                        let s = text.len();
                        text.push('\n');
                        runs.push(TextRun {
                            start: s,
                            end: text.len(),
                            font_family: r_font,
                            size_pt: r_size,
                            color: r_color,
                            is_bold: r_bold,
                            is_italic: r_italic,
                        });
                    }
                    "tab" if in_r => {
                        let s = text.len();
                        text.push_str("    ");
                        runs.push(TextRun {
                            start: s,
                            end: text.len(),
                            font_family: r_font,
                            size_pt: r_size,
                            color: r_color,
                            is_bold: r_bold,
                            is_italic: r_italic,
                        });
                    }
                    "blip" => {
                        if let Some(rid) =
                            attr_val(&attrs, "r:embed").or_else(|| attr_val(&attrs, "embed"))
                        {
                            if let Some(zip_path) = rels_map.get(rid) {
                                if let Ok(img_bytes) = zip.read_entry(zip_path, 8 * 1024 * 1024) {
                                    if let Ok((pixels, w, h)) = decode_plate_image(&img_bytes) {
                                        let pw = (w as f32).min(420.0);
                                        let ph = pw * (h as f32 / w.max(1) as f32);
                                        let pid = next_plate_id;
                                        next_plate_id += 1;
                                        plates.push(EmbeddedPlate {
                                            id: pid,
                                            page_index: 0,
                                            rel_x: 20.0,
                                            rel_y: 40.0 + (pid as f32 - 1.0) * 180.0,
                                            width: pw,
                                            height: ph,
                                            wrap: ImageWrapMode::BlockCenter,
                                            pixels,
                                            img_w: w,
                                            img_h: h,
                                        });
                                    }
                                }
                            }
                        }
                    }
                    "pgMar" => {
                        let parse_twips = |k: &str| -> Option<f32> {
                            attr_val(&attrs, k)
                                .and_then(|v| v.parse::<f32>().ok())
                                .map(|tw| (tw / TWIPS_PER_MM).clamp(3.0, 65.0))
                        };
                        if let Some(v) = parse_twips("w:left").or_else(|| parse_twips("left")) {
                            margins_mm.0 = v;
                        }
                        if let Some(v) = parse_twips("w:right").or_else(|| parse_twips("right")) {
                            margins_mm.1 = v;
                        }
                        if let Some(v) = parse_twips("w:top").or_else(|| parse_twips("top")) {
                            margins_mm.2 = v;
                        }
                        if let Some(v) = parse_twips("w:bottom").or_else(|| parse_twips("bottom"))
                        {
                            margins_mm.3 = v;
                        }
                    }
                    _ => {}
                }
            }
            XmlEvent::Text(chunk) if in_t && in_r => {
                let s = text.len();
                text.push_str(&chunk);
                runs.push(TextRun {
                    start: s,
                    end: text.len(),
                    font_family: r_font,
                    size_pt: r_size,
                    color: r_color,
                    is_bold: r_bold,
                    is_italic: r_italic,
                });
            }
            XmlEvent::End { name } => match local_name(&name) {
                "t" | "delText" => in_t = false,
                "rPr" => in_rpr = false,
                "r" => in_r = false,
                "p" => {
                    if let Some(slot) = aligns.iter_mut().find(|(o, _)| *o == p_start_off) {
                        slot.1 = p_align;
                    } else {
                        aligns.push((p_start_off, p_align));
                    }
                    in_p = false;
                }
                _ => {}
            },
            _ => {}
        }
    }

    let mut out = DecodedDocument {
        title,
        format: DocFormat::Docx,
        buffer: AttributedBuffer {
            text,
            runs,
            paragraph_aligns: aligns,
        },
        plates,
        margin_profile: MarginProfile::Custom,
        margins_mm,
        layout_paper_w_px: None,
    };
    out.normalize();
    Ok(out)
}
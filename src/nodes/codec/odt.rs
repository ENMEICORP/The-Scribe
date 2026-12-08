//! Pure-Rust Bidirectional OASIS ODF 1.2 `.odt` Codec
//! - `mimetype` written as entry #0, Stored (method 0), zero extra LFH bytes (offset 38 rule).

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

const ODT_MIME: &[u8] = b"application/vnd.oasis.opendocument.text";

#[derive(Clone, Copy)]
struct OdtStyle {
    font: FontFamily,
    size_pt: f32,
    color: u32,
    bold: bool,
    italic: bool,
    align: Option<TextAlign>,
}

impl Default for OdtStyle {
    fn default() -> Self {
        Self {
            font: FontFamily::Spectral,
            size_pt: 16.0,
            color: 0x001A1A1A,
            bold: false,
            italic: false,
            align: None,
        }
    }
}

pub fn export_odt(doc: &DecodedDocument) -> Result<Vec<u8>, CodecError> {
    let mut zw = ZipWriter::new();
    // OASIS ODF 1.2 Part 3: entry #0 must be Stored `mimetype` with 0 extra bytes
    zw.add_stored("mimetype", ODT_MIME);

    let paper_w_px = doc.layout_paper_w_px.unwrap_or(560.0).max(100.0);
    let px_per_mm = paper_w_px / 210.0;
    let mm_per_px = 1.0 / px_per_mm;
    let (ml, mr, mt, mb) = doc.margins_mm;
    let content_w_px = ((210.0 - ml - mr).max(30.0)) * px_per_mm;
    let content_h_px = ((297.0 - mt - mb).max(30.0)) * px_per_mm;

    let mut sorted_indices: Vec<usize> = (0..doc.plates.len()).collect();
    sorted_indices.sort_by(|&a, &b| {
        let pa = &doc.plates[a];
        let pb = &doc.plates[b];
        pa.page_index
            .cmp(&pb.page_index)
            .then_with(|| pa.rel_y.total_cmp(&pb.rel_y))
            .then_with(|| pa.rel_x.total_cmp(&pb.rel_x))
    });

    let mut manifest = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.2\">\
<manifest:file-entry manifest:full-path=\"/\" manifest:version=\"1.2\" manifest:media-type=\"application/vnd.oasis.opendocument.text\"/>\
<manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/>\
<manifest:file-entry manifest:full-path=\"styles.xml\" manifest:media-type=\"text/xml\"/>",
    );

    struct OdtPic {
        path: String,
        png: Vec<u8>,
        w_mm: f32,
        h_mm: f32,
        page_index: usize,
        rel_y: f32,
        height_px: f32,
        p_style: &'static str,
    }

    let mut pic_entries: Vec<OdtPic> = Vec::new();
    for (seq, &orig_idx) in sorted_indices.iter().enumerate() {
        let plate = &doc.plates[orig_idx];
        let png = encode_plate_png(&plate.pixels, plate.img_w, plate.img_h)?;
        let path = format!("Pictures/plate_{}.png", seq + 1);
        manifest.push_str(&format!(
            "<manifest:file-entry manifest:full-path=\"{path}\" manifest:media-type=\"image/png\"/>"
        ));
        let w_mm = (plate.width * mm_per_px).clamp(5.0, 204.0);
        let h_mm = (plate.height * mm_per_px).max(5.0);
        let p_style = match plate.wrap {
            ImageWrapMode::FloatLeft => "P_left",
            ImageWrapMode::BlockCenter => "P_center",
            ImageWrapMode::FloatRight => "P_right",
        };
        pic_entries.push(OdtPic {
            path,
            png,
            w_mm,
            h_mm,
            page_index: plate.page_index,
            rel_y: plate.rel_y,
            height_px: plate.height,
            p_style,
        });
    }
    manifest.push_str("</manifest:manifest>");
    zw.add_deflated("META-INF/manifest.xml", manifest.as_bytes());

    let styles_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
<office:document-styles xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" office:version=\"1.2\">\
<office:automatic-styles>\
<style:page-layout style:name=\"pm1\">\
<style:page-layout-properties fo:page-width=\"210mm\" fo:page-height=\"297mm\" \
fo:margin-top=\"{mt:.1}mm\" fo:margin-bottom=\"{mb:.1}mm\" fo:margin-left=\"{ml:.1}mm\" fo:margin-right=\"{mr:.1}mm\"/>\
</style:page-layout>\
</office:automatic-styles>\
<office:master-styles><style:master-page style:name=\"Standard\" style:page-layout-name=\"pm1\"/></office:master-styles>\
</office:document-styles>"
    );
    zw.add_deflated("styles.xml", styles_xml.as_bytes());

    for pic in &pic_entries {
        zw.add_stored(&pic.path, &pic.png);
    }

    let emit_pic_xml = |out: &mut String, idx: usize, pic: &OdtPic| {
        out.push_str(&format!(
            "<text:p text:style-name=\"{}\"><draw:frame draw:name=\"Plate{}\" text:anchor-type=\"as-char\" \
svg:width=\"{:.2}mm\" svg:height=\"{:.2}mm\"><draw:image xlink:href=\"{}\" \
xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/></draw:frame></text:p>",
            pic.p_style,
            idx + 1,
            pic.w_mm,
            pic.h_mm,
            pic.path
        ));
    };

    let mut span_styles = String::new();
    let mut style_map: HashMap<(u8, u32, u32, bool, bool), String> = HashMap::new();
    let mut body_xml = String::new();

    let text = &doc.buffer.text;
    let mut next_pic = 0usize;
    let mut cur_page = 0usize;
    let mut cur_y_px = 0.0f32;
    let mut p_start = 0usize;

    for raw_line in text.split('\n') {
        let p_end = p_start + raw_line.len();
        let p_style = match doc.buffer.alignment_at_offset(p_start) {
            TextAlign::Left => "P_left",
            TextAlign::Center => "P_center",
            TextAlign::Right => "P_right",
            TextAlign::Justify => "P_justify",
        };

        let runs: Vec<&TextRun> = doc
            .buffer
            .runs
            .iter()
            .filter(|r| r.end > p_start && r.start < p_end)
            .collect();

        let max_pt = runs.iter().map(|r| r.size_pt).fold(16.0f32, f32::max);
        let line_h_px = max_pt * 1.5;

        while next_pic < pic_entries.len() {
            let p = &pic_entries[next_pic];
            if p.page_index < cur_page
                || (p.page_index == cur_page && p.rel_y <= cur_y_px + line_h_px * 0.5)
            {
                emit_pic_xml(&mut body_xml, next_pic, p);
                if p.page_index == cur_page {
                    cur_y_px = cur_y_px.max(p.rel_y + p.height_px + 4.0);
                } else {
                    cur_page = p.page_index;
                    cur_y_px = p.rel_y + p.height_px + 4.0;
                }
                while cur_y_px > content_h_px {
                    cur_page += 1;
                    cur_y_px -= content_h_px;
                }
                next_pic += 1;
            } else {
                break;
            }
        }

        body_xml.push_str(&format!("<text:p text:style-name=\"{p_style}\">"));
        if runs.is_empty() {
            body_xml.push_str(&escape_xml(raw_line));
        } else {
            for r in runs {
                let s = r.start.max(p_start);
                let e = r.end.min(p_end);
                if s >= e {
                    continue;
                }
                let key = (
                    r.font_family as u8,
                    r.size_pt.to_bits(),
                    r.color & 0x00FF_FFFF,
                    r.is_bold,
                    r.is_italic,
                );
                let sname = if let Some(existing) = style_map.get(&key) {
                    existing.clone()
                } else {
                    let id = format!("T{}", style_map.len() + 1);
                    let fname = font_office_name(r.font_family);
                    let weight = if r.is_bold { "bold" } else { "normal" };
                    let slant = if r.is_italic { "italic" } else { "normal" };
                    let rgb = r.color & 0x00FF_FFFF;
                    span_styles.push_str(&format!(
                        "<style:style style:name=\"{id}\" style:family=\"text\">\
<style:text-properties style:font-name=\"{fname}\" fo:font-family=\"{fname}\" fo:font-size=\"{:.1}pt\" \
fo:color=\"#{rgb:06X}\" fo:font-weight=\"{weight}\" fo:font-style=\"{slant}\"/>\
</style:style>",
                        r.size_pt
                    ));
                    style_map.insert(key, id.clone());
                    id
                };
                body_xml.push_str(&format!(
                    "<text:span text:style-name=\"{sname}\">{}</text:span>",
                    escape_xml(&text[s..e])
                ));
            }
        }
        body_xml.push_str("</text:p>");

        let est_text_w = raw_line.chars().count() as f32 * (max_pt * 0.52);
        let wrapped_lines = (est_text_w / content_w_px).ceil().max(1.0);
        cur_y_px += wrapped_lines * line_h_px;
        while cur_y_px > content_h_px {
            cur_page += 1;
            cur_y_px -= content_h_px;
        }

        p_start = p_end + 1;
    }

    while next_pic < pic_entries.len() {
        emit_pic_xml(&mut body_xml, next_pic, &pic_entries[next_pic]);
        next_pic += 1;
    }

    let content_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
<office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" \
xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" \
xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" \
xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" office:version=\"1.2\">\
<office:automatic-styles>\
<style:style style:name=\"P_left\" style:family=\"paragraph\"><style:paragraph-properties fo:text-align=\"start\"/></style:style>\
<style:style style:name=\"P_center\" style:family=\"paragraph\"><style:paragraph-properties fo:text-align=\"center\"/></style:style>\
<style:style style:name=\"P_right\" style:family=\"paragraph\"><style:paragraph-properties fo:text-align=\"end\"/></style:style>\
<style:style style:name=\"P_justify\" style:family=\"paragraph\"><style:paragraph-properties fo:text-align=\"justify\"/></style:style>\
{span_styles}</office:automatic-styles>\
<office:body><office:text>{body_xml}</office:text></office:body></office:document-content>"
    );
    zw.add_deflated("content.xml", content_xml.as_bytes());
    Ok(zw.finish())
}

pub fn import_odt(title: String, bytes: &[u8]) -> Result<DecodedDocument, CodecError> {
    let zip = ZipArchive::parse(bytes)?;
    let content_bytes = zip.read_entry("content.xml", MAX_CODEC_BYTES)?;
    let content_str = String::from_utf8(content_bytes)
        .map_err(|_| CodecError::Xml("content.xml is not valid UTF-8"))?;

    let mut styles: HashMap<String, OdtStyle> = HashMap::new();
    let mut margins_mm = MarginProfile::IsoWriting.default_mm();

    if let Ok(st_bytes) = zip.read_entry("styles.xml", 4 * 1024 * 1024) {
        if let Ok(st_str) = String::from_utf8(st_bytes) {
            if let Ok(evs) = parse_xml(&st_str) {
                parse_odt_styles(&evs, &mut styles, &mut margins_mm);
            }
        }
    }

    let events = parse_xml(&content_str)?;
    parse_odt_styles(&events, &mut styles, &mut margins_mm);

    let mut text = String::new();
    let mut runs = Vec::new();
    let mut aligns = vec![(0usize, TextAlign::Left)];
    let mut plates = Vec::new();
    let mut next_plate_id = 1u64;

    let mut in_text_body = false;
    let mut list_depth = 0usize;
    let mut style_stack: Vec<OdtStyle> = vec![OdtStyle::default()];
    let mut in_para = false;
    let mut p_start_off = 0usize;
    let mut p_align = TextAlign::Left;
    let mut need_bullet = false;

    for ev in events {
        match ev {
            XmlEvent::Start { name, attrs } => {
                let loc = local_name(&name);
                if loc == "text" && name == "office:text" {
                    in_text_body = true;
                    continue;
                }
                if !in_text_body {
                    continue;
                }
                match loc {
                    "list" => list_depth += 1,
                    "p" | "h" => {
                        if !text.is_empty() && !text.ends_with('\n') {
                            text.push('\n');
                        }
                        in_para = true;
                        p_start_off = text.len();
                        let sname = attr_val(&attrs, "text:style-name").unwrap_or("");
                        let mut st = styles.get(sname).copied().unwrap_or_default();
                        if loc == "h" && st.size_pt <= 16.5 {
                            st.size_pt = 20.0;
                            st.bold = true;
                        }
                        p_align = st.align.unwrap_or(TextAlign::Left);
                        style_stack.push(st);
                        if list_depth > 0 && need_bullet {
                            let bs = text.len();
                            text.push_str("• ");
                            runs.push(TextRun {
                                start: bs,
                                end: text.len(),
                                font_family: st.font,
                                size_pt: st.size_pt,
                                color: st.color,
                                is_bold: st.bold,
                                is_italic: st.italic,
                            });
                            need_bullet = false;
                        }
                    }
                    "list-item" => need_bullet = true,
                    "span" if in_para => {
                        let sname = attr_val(&attrs, "text:style-name").unwrap_or("");
                        let st = styles
                            .get(sname)
                            .copied()
                            .unwrap_or(*style_stack.last().unwrap());
                        style_stack.push(st);
                    }
                    "image" => {
                        if let Some(href) = attr_val(&attrs, "xlink:href") {
                            let clean_path = href.trim_start_matches("./");
                            if let Ok(img_bytes) = zip.read_entry(clean_path, 8 * 1024 * 1024) {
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
                    _ => {}
                }
            }
            XmlEvent::Empty { name, attrs } if in_text_body => {
                let loc = local_name(&name);
                let st = *style_stack.last().unwrap();
                match loc {
                    "s" if in_para => {
                        let count = attr_val(&attrs, "text:c")
                            .and_then(|v| v.parse::<usize>().ok())
                            .unwrap_or(1)
                            .min(64);
                        let s = text.len();
                        for _ in 0..count {
                            text.push(' ');
                        }
                        runs.push(TextRun {
                            start: s,
                            end: text.len(),
                            font_family: st.font,
                            size_pt: st.size_pt,
                            color: st.color,
                            is_bold: st.bold,
                            is_italic: st.italic,
                        });
                    }
                    "tab" if in_para => {
                        let s = text.len();
                        text.push_str("    ");
                        runs.push(TextRun {
                            start: s,
                            end: text.len(),
                            font_family: st.font,
                            size_pt: st.size_pt,
                            color: st.color,
                            is_bold: st.bold,
                            is_italic: st.italic,
                        });
                    }
                    "line-break" if in_para => {
                        let s = text.len();
                        text.push('\n');
                        runs.push(TextRun {
                            start: s,
                            end: text.len(),
                            font_family: st.font,
                            size_pt: st.size_pt,
                            color: st.color,
                            is_bold: st.bold,
                            is_italic: st.italic,
                        });
                    }
                    "image" => {
                        if let Some(href) = attr_val(&attrs, "xlink:href") {
                            let clean_path = href.trim_start_matches("./");
                            if let Ok(img_bytes) = zip.read_entry(clean_path, 8 * 1024 * 1024) {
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
                    _ => {}
                }
            }
            XmlEvent::Text(chunk) if in_text_body && in_para => {
                let st = *style_stack.last().unwrap();
                let s = text.len();
                text.push_str(&chunk);
                runs.push(TextRun {
                    start: s,
                    end: text.len(),
                    font_family: st.font,
                    size_pt: st.size_pt,
                    color: st.color,
                    is_bold: st.bold,
                    is_italic: st.italic,
                });
            }
            XmlEvent::End { name } => {
                let loc = local_name(&name);
                if name == "office:text" {
                    in_text_body = false;
                } else if in_text_body {
                    match loc {
                        "list" => list_depth = list_depth.saturating_sub(1),
                        "p" | "h" => {
                            if let Some(slot) = aligns.iter_mut().find(|(o, _)| *o == p_start_off) {
                                slot.1 = p_align;
                            } else {
                                aligns.push((p_start_off, p_align));
                            }
                            if style_stack.len() > 1 {
                                style_stack.pop();
                            }
                            in_para = false;
                        }
                        "span" if in_para && style_stack.len() > 1 => {
                            style_stack.pop();
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    let mut out = DecodedDocument {
        title,
        format: DocFormat::Odt,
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

fn parse_odt_styles(
    events: &[XmlEvent],
    styles: &mut HashMap<String, OdtStyle>,
    margins_mm: &mut (f32, f32, f32, f32),
) {
    let mut cur_name: Option<String> = None;
    let mut cur_style = OdtStyle::default();

    for ev in events {
        match ev {
            XmlEvent::Start { name, attrs } | XmlEvent::Empty { name, attrs } => {
                match local_name(name) {
                    "style" => {
                        cur_name = attr_val(attrs, "style:name").map(|s| s.to_string());
                        cur_style = OdtStyle::default();
                    }
                    "text-properties" if cur_name.is_some() => {
                        if let Some(f) = attr_val(attrs, "style:font-name")
                            .or_else(|| attr_val(attrs, "fo:font-family"))
                        {
                            cur_style.font = parse_font_name(f);
                        }
                        if let Some(sz) = attr_val(attrs, "fo:font-size") {
                            if let Some(pt) =
                                sz.strip_suffix("pt").and_then(|n| n.trim().parse::<f32>().ok())
                            {
                                cur_style.size_pt = pt.clamp(8.0, 72.0);
                            }
                        }
                        if let Some(col) = attr_val(attrs, "fo:color") {
                            if let Some(hex) = col.strip_prefix('#') {
                                if let Ok(rgb) = u32::from_str_radix(hex, 16) {
                                    cur_style.color = rgb & 0x00FF_FFFF;
                                }
                            }
                        }
                        if attr_val(attrs, "fo:font-weight") == Some("bold") {
                            cur_style.bold = true;
                        }
                        if attr_val(attrs, "fo:font-style") == Some("italic") {
                            cur_style.italic = true;
                        }
                    }
                    "paragraph-properties" if cur_name.is_some() => {
                        if let Some(a) = attr_val(attrs, "fo:text-align") {
                            cur_style.align = Some(match a {
                                "center" => TextAlign::Center,
                                "end" | "right" => TextAlign::Right,
                                "justify" => TextAlign::Justify,
                                _ => TextAlign::Left,
                            });
                        }
                    }
                    "page-layout-properties" => {
                        let parse_mm = |k: &str| -> Option<f32> {
                            attr_val(attrs, k)
                                .and_then(|v| {
                                    if let Some(n) = v.strip_suffix("mm") {
                                        n.trim().parse::<f32>().ok()
                                    } else if let Some(n) = v.strip_suffix("cm") {
                                        n.trim().parse::<f32>().ok().map(|c| c * 10.0)
                                    } else if let Some(n) = v.strip_suffix("in") {
                                        n.trim().parse::<f32>().ok().map(|i| i * 25.4)
                                    } else {
                                        None
                                    }
                                })
                                .map(|m| m.clamp(3.0, 65.0))
                        };
                        if let Some(v) = parse_mm("fo:margin-left") {
                            margins_mm.0 = v;
                        }
                        if let Some(v) = parse_mm("fo:margin-right") {
                            margins_mm.1 = v;
                        }
                        if let Some(v) = parse_mm("fo:margin-top") {
                            margins_mm.2 = v;
                        }
                        if let Some(v) = parse_mm("fo:margin-bottom") {
                            margins_mm.3 = v;
                        }
                    }
                    _ => {}
                }
            }
            XmlEvent::End { name } if local_name(name) == "style" => {
                if let Some(k) = cur_name.take() {
                    styles.insert(k, cur_style);
                }
            }
            _ => {}
        }
    }
}
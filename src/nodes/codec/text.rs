//! Pure-Rust Bidirectional Codecs for `.txt`, `.md`, and `.tex` (HTML stripped)

use super::{
    CodecError, DecodedDocument, decode_base64, decode_plate_image, encode_base64,
    encode_plate_png,
};
use crate::nodes::editor::desk::TextAlign;
use crate::nodes::editor::richtext::{
    AttributedBuffer, EmbeddedPlate, FontFamily, ImageWrapMode, TextRun,
};
use crate::nodes::editor::session::{DocFormat, MarginProfile};

#[derive(Clone, Copy)]
struct StyleState {
    font: FontFamily,
    size_pt: f32,
    color: u32,
    bold: bool,
    italic: bool,
}

impl Default for StyleState {
    fn default() -> Self {
        Self {
            font: FontFamily::Spectral,
            size_pt: 16.0,
            color: 0x001A1A1A,
            bold: false,
            italic: false,
        }
    }
}

struct DocBuilder {
    text: String,
    runs: Vec<TextRun>,
    aligns: Vec<(usize, TextAlign)>,
    plates: Vec<EmbeddedPlate>,
    next_plate_id: u64,
}

impl DocBuilder {
    fn new() -> Self {
        Self {
            text: String::new(),
            runs: Vec::new(),
            aligns: vec![(0, TextAlign::Left)],
            plates: Vec::new(),
            next_plate_id: 1,
        }
    }

    fn push_str(&mut self, s: &str, st: StyleState) {
        if s.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(s);
        let end = self.text.len();
        self.runs.push(TextRun {
            start,
            end,
            font_family: st.font,
            size_pt: st.size_pt,
            color: st.color,
            is_bold: st.bold,
            is_italic: st.italic,
        });
    }

    fn push_char(&mut self, c: char, st: StyleState) {
        let start = self.text.len();
        self.text.push(c);
        let end = self.text.len();
        self.runs.push(TextRun {
            start,
            end,
            font_family: st.font,
            size_pt: st.size_pt,
            color: st.color,
            is_bold: st.bold,
            is_italic: st.italic,
        });
    }

    fn set_current_para_align(&mut self, align: TextAlign) {
        let p_start = match self.text.rfind('\n') {
            Some(nl) => nl + 1,
            None => 0,
        };
        if let Some(slot) = self.aligns.iter_mut().find(|(o, _)| *o == p_start) {
            slot.1 = align;
        } else {
            self.aligns.push((p_start, align));
        }
    }

    fn finish(
        self,
        title: String,
        format: DocFormat,
        margins_mm: (f32, f32, f32, f32),
    ) -> DecodedDocument {
        let mut doc = DecodedDocument {
            title,
            format,
            buffer: AttributedBuffer {
                text: self.text,
                runs: self.runs,
                paragraph_aligns: self.aligns,
            },
            plates: self.plates,
            margin_profile: MarginProfile::IsoWriting,
            margins_mm,
            layout_paper_w_px: None,
        };
        doc.normalize();
        doc
    }
}

fn split_paragraph_runs<'a>(
    doc: &'a DecodedDocument,
) -> Vec<(usize, &'a str, TextAlign, Vec<&'a TextRun>)> {
    let text = &doc.buffer.text;
    let mut out = Vec::new();
    let mut p_start = 0usize;

    for raw_line in text.split('\n') {
        let p_end = p_start + raw_line.len();
        let align = doc.buffer.alignment_at_offset(p_start);
        let runs: Vec<&TextRun> = doc
            .buffer
            .runs
            .iter()
            .filter(|r| r.end > p_start && r.start < p_end)
            .collect();
        out.push((p_start, raw_line, align, runs));
        p_start = p_end + 1;
    }
    out
}

// =========================================================================
// PLAIN TEXT (.txt)
// =========================================================================

pub fn export_txt(doc: &DecodedDocument) -> Vec<u8> {
    doc.buffer.text.as_bytes().to_vec()
}

pub fn import_txt(title: String, bytes: &[u8]) -> Result<DecodedDocument, CodecError> {
    let raw = String::from_utf8_lossy(bytes)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut b = DocBuilder::new();
    b.push_str(&raw, StyleState::default());
    Ok(b.finish(
        title,
        DocFormat::PlainText,
        MarginProfile::IsoWriting.default_mm(),
    ))
}

// =========================================================================
// MARKDOWN (.md)
// =========================================================================

pub fn export_md(doc: &DecodedDocument) -> Vec<u8> {
    let mut out = String::with_capacity(doc.buffer.text.len() + 256);
    let paras = split_paragraph_runs(doc);

    for (idx, (p_start, line, _align, runs)) in paras.iter().enumerate() {
        let p_end = p_start + line.len();
        let max_pt = runs.iter().map(|r| r.size_pt).fold(16.0f32, f32::max);

        if line.starts_with("• ") {
            out.push_str("- ");
        } else if max_pt >= 24.0 && !line.trim().is_empty() {
            out.push_str("# ");
        } else if max_pt >= 20.0 && !line.trim().is_empty() {
            out.push_str("## ");
        } else if max_pt >= 18.0 && !line.trim().is_empty() {
            out.push_str("### ");
        }

        if runs.is_empty() {
            out.push_str(line.strip_prefix("• ").unwrap_or(line));
        } else {
            let mut cursor = if line.starts_with("• ") {
                *p_start + "• ".len()
            } else {
                *p_start
            };
            for r in runs {
                if r.end <= cursor {
                    continue;
                }
                if r.start > cursor {
                    out.push_str(&doc.buffer.text[cursor..r.start.min(p_end)]);
                }
                let seg_s = r.start.max(cursor);
                let seg_e = r.end.min(p_end);
                if seg_s < seg_e {
                    let seg = &doc.buffer.text[seg_s..seg_e];
                    let is_mono = r.font_family.is_monospace();
                    if is_mono {
                        out.push('`');
                        out.push_str(seg);
                        out.push('`');
                    } else if r.is_bold && r.is_italic && max_pt < 18.0 {
                        out.push_str("***");
                        out.push_str(seg);
                        out.push_str("***");
                    } else if r.is_bold && max_pt < 18.0 {
                        out.push_str("**");
                        out.push_str(seg);
                        out.push_str("**");
                    } else if r.is_italic {
                        out.push('*');
                        out.push_str(seg);
                        out.push('*');
                    } else {
                        out.push_str(seg);
                    }
                    cursor = seg_e;
                }
            }
            if cursor < p_end {
                out.push_str(&doc.buffer.text[cursor..p_end]);
            }
        }
        if idx + 1 < paras.len() {
            out.push('\n');
        }
    }

    for (i, plate) in doc.plates.iter().enumerate() {
        if let Ok(png) = encode_plate_png(&plate.pixels, plate.img_w, plate.img_h) {
            let b64 = encode_base64(&png);
            out.push_str(&format!(
                "\n\n![plate_{}](data:image/png;base64,{})\n",
                i + 1,
                b64
            ));
        }
    }

    out.into_bytes()
}

pub fn import_md(title: String, bytes: &[u8]) -> Result<DecodedDocument, CodecError> {
    let raw = String::from_utf8_lossy(bytes)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut b = DocBuilder::new();
    let lines: Vec<&str> = raw.split('\n').collect();

    for (li, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("![") {
            if let Some(close_br) = rest.find("](") {
                let after_url = &rest[close_br + 2..];
                if let Some(close_par) = after_url.find(')') {
                    let url = after_url[..close_par].trim();
                    if let Some(b64_part) = url
                        .strip_prefix("data:image/png;base64,")
                        .or_else(|| url.strip_prefix("data:image/jpeg;base64,"))
                    {
                        if let Ok(img_bytes) = decode_base64(b64_part) {
                            if let Ok((pixels, w, h)) = decode_plate_image(&img_bytes) {
                                let pw = (w as f32).min(420.0);
                                let ph = pw * (h as f32 / w.max(1) as f32);
                                let pid = b.next_plate_id;
                                b.next_plate_id += 1;
                                b.plates.push(EmbeddedPlate {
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
                                continue;
                            }
                        }
                    }
                }
            }
        }

        let mut base = StyleState::default();
        let content = if let Some(s) = line.strip_prefix("### ") {
            base.size_pt = 18.0;
            base.bold = true;
            s
        } else if let Some(s) = line.strip_prefix("## ") {
            base.size_pt = 20.0;
            base.bold = true;
            s
        } else if let Some(s) = line.strip_prefix("# ") {
            base.size_pt = 24.0;
            base.bold = true;
            s
        } else if let Some(s) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            b.push_str("• ", base);
            s
        } else {
            *line
        };

        parse_md_inline(content, base, &mut b);
        if li + 1 < lines.len() {
            b.push_char('\n', StyleState::default());
        }
    }

    Ok(b.finish(
        title,
        DocFormat::Markdown,
        MarginProfile::IsoWriting.default_mm(),
    ))
}

fn parse_md_inline(s: &str, base: StyleState, b: &mut DocBuilder) {
    let mut rest = s;
    while !rest.is_empty() {
        if rest.starts_with("***") {
            if let Some(end) = rest[3..].find("***") {
                let mut st = base;
                st.bold = true;
                st.italic = true;
                b.push_str(&rest[3..3 + end], st);
                rest = &rest[3 + end + 3..];
                continue;
            }
        }
        if rest.starts_with("**") {
            if let Some(end) = rest[2..].find("**") {
                let mut st = base;
                st.bold = true;
                b.push_str(&rest[2..2 + end], st);
                rest = &rest[2 + end + 2..];
                continue;
            }
        }
        if rest.starts_with('*') {
            if let Some(end) = rest[1..].find('*') {
                let mut st = base;
                st.italic = true;
                b.push_str(&rest[1..1 + end], st);
                rest = &rest[1 + end + 1..];
                continue;
            }
        }
        if rest.starts_with('`') {
            if let Some(end) = rest[1..].find('`') {
                let mut st = base;
                st.font = FontFamily::JetBrainsMono;
                b.push_str(&rest[1..1 + end], st);
                rest = &rest[1 + end + 1..];
                continue;
            }
        }
        let ch = rest.chars().next().unwrap();
        b.push_char(ch, base);
        rest = &rest[ch.len_utf8()..];
    }
}

// =========================================================================
// LATEX (.tex) — HYBRID SPECTRAL PROSE + NEWCMMATH EQUATIONS
// =========================================================================

fn tex_group_end(s: &str, open: char, close: char) -> Option<usize> {
    if !s.starts_with(open) {
        return None;
    }
    let mut depth = 0usize;
    let mut escaped = false;
    for (idx, ch) in s.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
        } else if ch == open {
            depth += 1;
        } else if ch == close {
            depth -= 1;
            if depth == 0 {
                return Some(idx);
            }
        }
    }
    None
}

fn tex_superscript_ascii(ch: char) -> Option<&'static str> {
    Some(match ch {
        '⁰' => "0", '¹' => "1", '²' => "2", '³' => "3", '⁴' => "4",
        '⁵' => "5", '⁶' => "6", '⁷' => "7", '⁸' => "8", '⁹' => "9",
        '⁺' => "+", '⁻' => "-", '⁼' => "=", '⁽' => "(", '⁾' => ")",
        'ⁿ' => "n", 'ⁱ' => "i",
        _ => return None,
    })
}

fn tex_subscript_ascii(ch: char) -> Option<&'static str> {
    Some(match ch {
        '₀' => "0", '₁' => "1", '₂' => "2", '₃' => "3", '₄' => "4",
        '₅' => "5", '₆' => "6", '₇' => "7", '₈' => "8", '₉' => "9",
        '₊' => "+", '₋' => "-", '₌' => "=", '₍' => "(", '₎' => ")",
        'ₐ' => "a", 'ₑ' => "e", 'ᵢ' => "i", 'ⱼ' => "j", 'ₖ' => "k",
        'ₘ' => "m", 'ₙ' => "n", 'ₒ' => "o", 'ₚ' => "p", 'ᵣ' => "r",
        'ₛ' => "s", 'ₜ' => "t", 'ᵤ' => "u", 'ᵥ' => "v", 'ₓ' => "x",
        _ => return None,
    })
}

fn tex_reverse_math_symbol(ch: char) -> Option<&'static str> {
    Some(match ch {
        'ℂ' => "\\mathbb{C}", 'ℍ' => "\\mathbb{H}", 'ℕ' => "\\mathbb{N}",
        'ℙ' => "\\mathbb{P}", 'ℚ' => "\\mathbb{Q}", 'ℝ' => "\\mathbb{R}",
        'ℤ' => "\\mathbb{Z}",
        '𝒜' => "\\mathcal{A}", 'ℬ' => "\\mathcal{B}", '𝒞' => "\\mathcal{C}",
        '𝒟' => "\\mathcal{D}", 'ℰ' => "\\mathcal{E}", 'ℱ' => "\\mathcal{F}",
        '𝒢' => "\\mathcal{G}", 'ℋ' => "\\mathcal{H}", 'ℐ' => "\\mathcal{I}",
        '𝒥' => "\\mathcal{J}", '𝒦' => "\\mathcal{K}", 'ℒ' => "\\mathcal{L}",
        'ℳ' => "\\mathcal{M}", '𝒩' => "\\mathcal{N}", '𝒪' => "\\mathcal{O}",
        '𝒫' => "\\mathcal{P}", '𝒬' => "\\mathcal{Q}", 'ℛ' => "\\mathcal{R}",
        '𝒮' => "\\mathcal{S}", '𝒯' => "\\mathcal{T}", '𝒰' => "\\mathcal{U}",
        '𝒱' => "\\mathcal{V}", '𝒲' => "\\mathcal{W}", '𝒳' => "\\mathcal{X}",
        '𝒴' => "\\mathcal{Y}", '𝒵' => "\\mathcal{Z}",
        'α' => "\\alpha", 'β' => "\\beta", 'γ' => "\\gamma", 'δ' => "\\delta",
        'ε' => "\\epsilon", 'ζ' => "\\zeta", 'η' => "\\eta", 'θ' => "\\theta",
        'ι' => "\\iota", 'κ' => "\\kappa", 'λ' => "\\lambda", 'μ' => "\\mu",
        'ν' => "\\nu", 'ξ' => "\\xi", 'π' => "\\pi", 'ρ' => "\\rho",
        'σ' => "\\sigma", 'τ' => "\\tau", 'υ' => "\\upsilon", 'φ' => "\\phi",
        'χ' => "\\chi", 'ψ' => "\\psi", 'ω' => "\\omega",
        'Γ' => "\\Gamma", 'Δ' => "\\Delta", 'Θ' => "\\Theta", 'Λ' => "\\Lambda",
        'Ξ' => "\\Xi", 'Π' => "\\Pi", 'Σ' => "\\Sigma", 'Υ' => "\\Upsilon",
        'Φ' => "\\Phi", 'Ψ' => "\\Psi", 'Ω' => "\\Omega",
        '∫' => "\\int", '∬' => "\\iint", '∭' => "\\iiint", '∮' => "\\oint",
        '∑' => "\\sum", '∏' => "\\prod", '∐' => "\\coprod",
        '∂' => "\\partial", '∇' => "\\nabla", '∞' => "\\infty",
        '≤' => "\\leq", '≥' => "\\geq", '≠' => "\\neq", '≈' => "\\approx",
        '∼' => "\\sim", '≡' => "\\equiv", '≅' => "\\cong", '∝' => "\\propto",
        '≪' => "\\ll", '≫' => "\\gg",
        '×' => "\\times", '÷' => "\\div", '·' => "\\cdot", '⋯' => "\\cdots",
        '±' => "\\pm", '∓' => "\\mp", '∗' => "\\ast", '⋆' => "\\star",
        '∘' => "\\circ", '⊕' => "\\oplus", '⊗' => "\\otimes",
        '→' => "\\to", '←' => "\\leftarrow", '↔' => "\\leftrightarrow",
        '⇒' => "\\Rightarrow", '⇐' => "\\Leftarrow", '⇔' => "\\Leftrightarrow",
        '↦' => "\\mapsto",
        '∀' => "\\forall", '∃' => "\\exists", '∄' => "\\nexists",
        '¬' => "\\neg", '∧' => "\\wedge", '∨' => "\\vee",
        '∈' => "\\in", '∉' => "\\notin", '∋' => "\\ni",
        '⊂' => "\\subset", '⊆' => "\\subseteq", '⊃' => "\\supset",
        '⊇' => "\\supseteq", '∪' => "\\cup", '∩' => "\\cap",
        '∖' => "\\setminus", '∅' => "\\emptyset",
        '∠' => "\\angle", '⊥' => "\\perp", '∥' => "\\parallel",
        'ℏ' => "\\hbar", 'ℓ' => "\\ell", 'ℜ' => "\\Re", 'ℑ' => "\\Im",
        'ℵ' => "\\aleph", '′' => "'", '°' => "^{\\circ}",
        _ => return None,
    })
}

fn next_is_math_token(s: &str) -> bool {
    if s.starts_with("\\frac{") || s.starts_with("\\dfrac{") || s.starts_with("\\tfrac{")
        || s.starts_with("\\sqrt{") || s.starts_with("\\sqrt[")
    {
        return true;
    }
    let Some(ch) = s.chars().next() else {
        return false;
    };
    ch == '√'
        || tex_superscript_ascii(ch).is_some()
        || tex_subscript_ascii(ch).is_some()
        || tex_reverse_math_symbol(ch).is_some()
}

fn starts_with_math_after_op(s: &str) -> bool {
    let t = s.trim_start_matches(' ');
    let after_op = if t.starts_with(|c| matches!(c, '+' | '-' | '=' | '<' | '>' | ',' | '/')) {
        t[1..].trim_start_matches(' ')
    } else {
        t
    };
    !after_op.is_empty() && next_is_math_token(after_op)
}

fn push_math_token(out: &mut String, in_math: &mut bool, tok: &str) {
    if !*in_math {
        out.push('$');
        *in_math = true;
    } else if tok.starts_with(|c: char| c.is_ascii_alphanumeric())
        && out.ends_with(|c: char| c.is_ascii_alphabetic())
    {
        out.push(' ');
    }
    out.push_str(tok);
}

fn close_math_if_open(out: &mut String, in_math: &mut bool) {
    if *in_math {
        out.push('$');
        *in_math = false;
    }
}

fn escape_tex_body(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    let mut in_math = false;

    while !rest.is_empty() {
        if rest.starts_with("\\frac{") || rest.starts_with("\\dfrac{") || rest.starts_with("\\tfrac{") {
            let cmd_end = if rest.starts_with("\\frac{") { 5 } else { 6 };
            if let Some((_, after_num)) = read_braced(&rest[cmd_end..]) {
                if let Some((_, after_den)) = read_braced(after_num) {
                    let consumed = rest.len() - after_den.len();
                    push_math_token(&mut out, &mut in_math, &rest[..consumed]);
                    rest = after_den;
                    continue;
                }
            }
        }
        if rest.starts_with("\\sqrt{") || rest.starts_with("\\sqrt[") {
            let (after_opt, _) = skip_optional_bracket(&rest[5..]);
            if let Some((_, after_arg)) = read_braced(after_opt) {
                let consumed = rest.len() - after_arg.len();
                push_math_token(&mut out, &mut in_math, &rest[..consumed]);
                rest = after_arg;
                continue;
            }
        }

        let ch = rest.chars().next().unwrap();
        if ch == '√' {
            let after = &rest[ch.len_utf8()..];
            if let Some(end) = tex_group_end(after, '(', ')') {
                let tok = format!("\\sqrt{{{}}}", &after[1..end]);
                push_math_token(&mut out, &mut in_math, &tok);
                rest = &after[end + 1..];
            } else if let Some(arg) = after.chars().next().filter(|c| c.is_alphanumeric()) {
                let tok = format!("\\sqrt{{{arg}}}");
                push_math_token(&mut out, &mut in_math, &tok);
                rest = &after[arg.len_utf8()..];
            } else {
                push_math_token(&mut out, &mut in_math, "\\surd");
                rest = after;
            }
            continue;
        }

        if tex_superscript_ascii(ch).is_some() {
            let mut group = String::new();
            while let Some(c) = rest.chars().next() {
                let Some(ascii) = tex_superscript_ascii(c) else { break };
                group.push_str(ascii);
                rest = &rest[c.len_utf8()..];
            }
            let tok = format!("^{{{group}}}");
            push_math_token(&mut out, &mut in_math, &tok);
            continue;
        }
        if tex_subscript_ascii(ch).is_some() {
            let mut group = String::new();
            while let Some(c) = rest.chars().next() {
                let Some(ascii) = tex_subscript_ascii(c) else { break };
                group.push_str(ascii);
                rest = &rest[c.len_utf8()..];
            }
            let tok = format!("_{{{group}}}");
            push_math_token(&mut out, &mut in_math, &tok);
            continue;
        }
        if let Some(sym) = tex_reverse_math_symbol(ch) {
            push_math_token(&mut out, &mut in_math, sym);
            rest = &rest[ch.len_utf8()..];
            continue;
        }

        if in_math && matches!(ch, ' ' | '+' | '-' | '=' | '<' | '>' | '/' | ',') {
            if starts_with_math_after_op(&rest[ch.len_utf8()..]) {
                out.push(ch);
                rest = &rest[ch.len_utf8()..];
                continue;
            }
        }

        close_math_if_open(&mut out, &mut in_math);
        match ch {
            '\\' => out.push_str("\\textbackslash{}"),
            '&' => out.push_str("\\&"),
            '%' => out.push_str("\\%"),
            '$' => out.push_str("\\$"),
            '#' => out.push_str("\\#"),
            '_' => out.push_str("\\_"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            '^' => out.push_str("\\textasciicircum{}"),
            '~' => out.push_str("\\textasciitilde{}"),
            '…' => out.push_str("\\ldots{}"),
            '•' => out.push_str("\\textbullet{}"),
            '—' => out.push_str("---"),
            '–' => out.push_str("--"),
            '“' => out.push_str("``"),
            '”' => out.push_str("''"),
            '\u{00A0}' => out.push('~'),
            _ => out.push(ch),
        }
        rest = &rest[ch.len_utf8()..];
    }
    close_math_if_open(&mut out, &mut in_math);
    out
}

fn parse_numbered_list_prefix(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i > 0 && i + 1 < bytes.len() && bytes[i] == b'.' && bytes[i + 1] == b' ' {
        Some(i + 2)
    } else {
        None
    }
}

fn detect_tex_heading_level(line: &str, runs: &[&TextRun]) -> Option<u8> {
    if line.trim().is_empty() || runs.is_empty() {
        return None;
    }
    let mut min_size = f32::MAX;
    let mut all_bold = true;
    for r in runs {
        if r.end <= r.start {
            continue;
        }
        if !r.is_bold {
            all_bold = false;
            break;
        }
        min_size = min_size.min(r.size_pt);
    }
    if !all_bold || min_size == f32::MAX {
        return None;
    }
    if min_size >= 22.0 {
        Some(1)
    } else if min_size >= 18.0 {
        Some(2)
    } else {
        None
    }
}

fn sanitize_tex_stem(title: &str) -> String {
    let base = std::path::Path::new(title)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(title);
    let clean: String = base
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    if clean.is_empty() {
        "scribe_doc".to_string()
    } else {
        clean
    }
}

pub fn export_tex(doc: &DecodedDocument) -> Vec<u8> {
    export_tex_internal(doc, None).unwrap_or_default()
}

pub fn export_tex_to_path(doc: &DecodedDocument, out_path: &std::path::Path) -> Result<(), CodecError> {
    let bytes = export_tex_internal(doc, Some(out_path))?;
    std::fs::write(out_path, &bytes)?;
    Ok(())
}

fn export_tex_internal(
    doc: &DecodedDocument,
    out_path: Option<&std::path::Path>,
) -> Result<Vec<u8>, CodecError> {
    let (ml, mr, mt, mb) = doc.margins_mm;
    let mut out = format!(
        "\\documentclass[11pt,a4paper]{{article}}\n\
         \\usepackage{{iftex}}\n\
         \\ifPDFTeX\n  \\usepackage[utf8]{{inputenc}}\n  \\usepackage[T1]{{fontenc}}\n\\fi\n\
         \\usepackage{{amsmath,amssymb}}\n\
         \\usepackage{{xcolor}}\n\
         \\usepackage{{graphicx}}\n\
         \\usepackage[left={ml:.1}mm,right={mr:.1}mm,top={mt:.1}mm,bottom={mb:.1}mm]{{geometry}}\n\
         \\begin{{document}}\n\n"
    );

    let paras = split_paragraph_runs(doc);
    let mut in_itemize = false;
    let mut in_enumerate = false;

    for (p_start, line, align, runs) in &paras {
        let p_end = p_start + line.len();
        let is_bullet = line.starts_with("• ");
        let num_prefix_len = if !is_bullet {
            parse_numbered_list_prefix(line)
        } else {
            None
        };
        let is_numbered = num_prefix_len.is_some();

        if in_itemize && !is_bullet {
            out.push_str("\\end{itemize}\n");
            in_itemize = false;
        }
        if in_enumerate && !is_numbered {
            out.push_str("\\end{enumerate}\n");
            in_enumerate = false;
        }
        if is_bullet && !in_itemize {
            out.push_str("\\begin{itemize}\n");
            in_itemize = true;
        } else if is_numbered && !in_enumerate {
            out.push_str("\\begin{enumerate}\n");
            in_enumerate = true;
        }

        let heading_lvl = if !is_bullet && !is_numbered {
            detect_tex_heading_level(line, runs)
        } else {
            None
        };

        let env = if heading_lvl.is_some() {
            None
        } else {
            match align {
                TextAlign::Center => Some("center"),
                TextAlign::Right => Some("flushright"),
                _ => None,
            }
        };
        if let Some(e) = env {
            out.push_str(&format!("\\begin{{{e}}}\n"));
        }

        if is_bullet || is_numbered {
            out.push_str("  \\item ");
        } else if let Some(lvl) = heading_lvl {
            out.push_str(if lvl == 1 { "\\section*{" } else { "\\subsection*{" });
        }

        let skip_len = if is_bullet {
            "• ".len()
        } else {
            num_prefix_len.unwrap_or(0)
        };

        if runs.is_empty() {
            let body = &line[skip_len.min(line.len())..];
            out.push_str(&escape_tex_body(body));
        } else {
            let skip_prefix = *p_start + skip_len;
            for r in runs {
                let s = r.start.max(skip_prefix);
                let e = r.end.min(p_end);
                if s >= e {
                    continue;
                }
                let mut frag = escape_tex_body(&doc.buffer.text[s..e]);
                if r.font_family.is_monospace() {
                    frag = format!("\\texttt{{{frag}}}");
                }
                if heading_lvl.is_none() {
                    if r.is_bold {
                        frag = format!("\\textbf{{{frag}}}");
                    }
                    if r.is_italic {
                        frag = format!("\\textit{{{frag}}}");
                    }
                    if r.size_pt >= 22.0 {
                        frag = format!("{{\\Large {frag}}}");
                    } else if r.size_pt >= 18.0 {
                        frag = format!("{{\\large {frag}}}");
                    }
                }
                let rgb = r.color & 0x00FF_FFFF;
                if rgb != 0x001A_1A1A && rgb != 0 {
                    frag = format!("\\textcolor[HTML]{{{rgb:06X}}}{{{frag}}}");
                }
                out.push_str(&frag);
            }
        }

        if heading_lvl.is_some() {
            out.push('}');
        }
        if let Some(e) = env {
            out.push_str(&format!("\n\\end{{{e}}}"));
        }
        out.push_str("\n\n");
    }

    if in_itemize {
        out.push_str("\\end{itemize}\n");
    }
    if in_enumerate {
        out.push_str("\\end{enumerate}\n");
    }

    if !doc.plates.is_empty() {
        let stem = out_path
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str())
            .map(sanitize_tex_stem)
            .unwrap_or_else(|| sanitize_tex_stem(&doc.title));
        for (idx, plate) in doc.plates.iter().enumerate() {
            let plate_num = idx + 1;
            if let Some(target_tex) = out_path {
                let png_name = format!("{stem}_plate_{plate_num}.png");
                let parent = target_tex.parent().unwrap_or_else(|| std::path::Path::new("."));
                let png_path = parent.join(&png_name);
                let png_bytes = encode_plate_png(&plate.pixels, plate.img_w, plate.img_h)?;
                std::fs::write(png_path, &png_bytes)?;
                out.push_str(&format!(
                    "\\begin{{figure}}[htbp]\n  \\centering\n  \\includegraphics[width=0.85\\linewidth]{{{png_name}}}\n\\end{{figure}}\n\n"
                ));
            } else {
                out.push_str(&format!(
                    "% Embedded plate #{plate_num} ({}x{} px)\n",
                    plate.img_w, plate.img_h
                ));
            }
        }
    }

    out.push_str("\\end{document}\n");
    Ok(out.into_bytes())
}

#[derive(Clone, Copy)]
enum TexListKind {
    Itemize,
    Enumerate(usize),
    Bibliography,
}

struct TexImportCtx<'a> {
    b: &'a mut DocBuilder,
    base_dir: Option<&'a std::path::Path>,
    title: Option<String>,
    author: Option<String>,
    date: Option<String>,
    list_stack: Vec<TexListKind>,
    bib_counter: usize,
    in_tabular: bool,
}

fn parse_tex_length_mm(raw: &str) -> Option<f32> {
    let t = raw.trim();
    if let Some(v) = t.strip_suffix("mm").and_then(|n| n.trim().parse::<f32>().ok()) {
        Some(v)
    } else if let Some(v) = t.strip_suffix("cm").and_then(|n| n.trim().parse::<f32>().ok()) {
        Some(v * 10.0)
    } else if let Some(v) = t.strip_suffix("in").and_then(|n| n.trim().parse::<f32>().ok()) {
        Some(v * 25.4)
    } else if let Some(v) = t.strip_suffix("pt").and_then(|n| n.trim().parse::<f32>().ok()) {
        Some(v * 25.4 / 72.27)
    } else {
        None
    }
}

fn apply_geometry_opts(opts: &str, margins: &mut (f32, f32, f32, f32)) {
    for kv in opts.split(',') {
        if let Some((k, v)) = kv.trim().split_once('=') {
            if let Some(mm) = parse_tex_length_mm(v) {
                let c = mm.clamp(3.0, 65.0);
                match k.trim() {
                    "margin" => *margins = (c, c, c, c),
                    "hmargin" => {
                        margins.0 = c;
                        margins.1 = c;
                    }
                    "vmargin" => {
                        margins.2 = c;
                        margins.3 = c;
                    }
                    "left" => margins.0 = c,
                    "right" => margins.1 = c,
                    "top" => margins.2 = c,
                    "bottom" => margins.3 = c,
                    _ => {}
                }
            }
        }
    }
}

fn extract_preamble_cmd(preamble: &str, name: &str) -> Option<String> {
    let needle = format!("\\{name}");
    let mut search = preamble;
    while let Some(pos) = search.find(&needle) {
        let after = &search[pos + needle.len()..];
        let next_ch = after.chars().next();
        if matches!(next_ch, Some(c) if c.is_ascii_alphabetic()) {
            search = after;
            continue;
        }
        let (rem_opt, _) = skip_optional_bracket(after);
        if let Some((arg, _)) = read_braced(rem_opt) {
            return Some(arg.to_string());
        }
        search = after;
    }
    None
}

fn strip_tex_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    for line in src.split('\n') {
        let mut escaped = false;
        let mut cut = line.len();
        for (i, ch) in line.char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            if ch == '\\' {
                escaped = true;
            } else if ch == '%' {
                cut = i;
                break;
            }
        }
        out.push_str(&line[..cut]);
        out.push('\n');
    }
    out
}

pub fn import_tex(title: String, bytes: &[u8]) -> Result<DecodedDocument, CodecError> {
    import_tex_internal(title, bytes, None)
}

pub fn import_tex_with_base_dir(
    title: String,
    bytes: &[u8],
    base_dir: Option<&std::path::Path>,
) -> Result<DecodedDocument, CodecError> {
    import_tex_internal(title, bytes, base_dir)
}

fn import_tex_internal(
    title: String,
    bytes: &[u8],
    base_dir: Option<&std::path::Path>,
) -> Result<DecodedDocument, CodecError> {
    let raw = String::from_utf8_lossy(bytes)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut margins = MarginProfile::IsoWriting.default_mm();

    let (preamble, body) = if let Some(start) = raw.find("\\begin{document}") {
        let pre = &raw[..start];
        let after = &raw[start + "\\begin{document}".len()..];
        let doc_body = after.split("\\end{document}").next().unwrap_or(after);
        (pre, doc_body)
    } else {
        ("", raw.as_str())
    };

    let clean_pre = strip_tex_comments(preamble);
    let mut scan = clean_pre.as_str();
    while let Some(pos) = scan.find("\\usepackage") {
        let after = &scan[pos + "\\usepackage".len()..];
        let (rem_opt, opt) = skip_optional_bracket(after);
        if let Some((pkg, rest)) = read_braced(rem_opt) {
            if pkg.trim() == "geometry" {
                if let Some(opts) = opt {
                    apply_geometry_opts(opts, &mut margins);
                }
            }
            scan = rest;
        } else {
            scan = after;
        }
    }
    if let Some(opts) = extract_preamble_cmd(&clean_pre, "geometry") {
        apply_geometry_opts(&opts, &mut margins);
    }

    let meta_title = extract_preamble_cmd(&clean_pre, "title");
    let meta_author = extract_preamble_cmd(&clean_pre, "author");
    let meta_date = extract_preamble_cmd(&clean_pre, "date");

    let mut b = DocBuilder::new();
    let mut ctx = TexImportCtx {
        b: &mut b,
        base_dir,
        title: meta_title,
        author: meta_author,
        date: meta_date,
        list_stack: Vec::new(),
        bib_counter: 0,
        in_tabular: false,
    };
    let base = StyleState::default();
    parse_tex_slice(body.trim(), base, TextAlign::Left, &mut ctx);
    while b.text.ends_with('\n') {
        b.text.pop();
        let len = b.text.len();
        for r in &mut b.runs {
            r.end = r.end.min(len);
        }
    }
    Ok(b.finish(title, DocFormat::Latex, margins))
}

fn read_braced(s: &str) -> Option<(&str, &str)> {
    let trimmed = s.trim_start();
    if !trimmed.starts_with('{') {
        return None;
    }
    let mut depth = 0usize;
    let mut escaped = false;
    for (idx, ch) in trimmed.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&trimmed[1..idx], &trimmed[idx + 1..]));
                }
            }
            _ => {}
        }
    }
    None
}

fn skip_optional_bracket(s: &str) -> (&str, Option<&str>) {
    let t = s.trim_start();
    if let Some(after) = t.strip_prefix('[') {
        let mut depth = 1usize;
        let mut escaped = false;
        for (idx, ch) in after.char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            if ch == '\\' {
                escaped = true;
            } else if ch == '[' {
                depth += 1;
            } else if ch == ']' {
                depth -= 1;
                if depth == 0 {
                    return (&after[idx + 1..], Some(&after[..idx]));
                }
            }
        }
    }
    (s, None)
}

fn map_tex_symbol(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "sim" => "∼",
        "approx" => "≈",
        "equiv" => "≡",
        "cong" => "≅",
        "propto" => "∝",
        "leq" | "le" => "≤",
        "geq" | "ge" => "≥",
        "neq" | "ne" => "≠",
        "ll" => "≪",
        "gg" => "≫",
        "cdot" => "·",
        "cdots" => "⋯",
        "ldots" | "dots" => "…",
        "times" => "×",
        "div" => "÷",
        "pm" => "±",
        "mp" => "∓",
        "ast" => "∗",
        "star" => "⋆",
        "circ" => "∘",
        "bullet" | "textbullet" => "•",
        "oplus" => "⊕",
        "otimes" => "⊗",
        "nabla" => "∇",
        "partial" => "∂",
        "infty" => "∞",
        "int" => "∫",
        "iint" => "∬",
        "iiint" => "∭",
        "oint" => "∮",
        "sum" => "∑",
        "prod" => "∏",
        "coprod" => "∐",
        "to" | "rightarrow" => "→",
        "leftarrow" | "gets" => "←",
        "leftrightarrow" => "↔",
        "Rightarrow" | "implies" => "⇒",
        "Leftarrow" => "⇐",
        "Leftrightarrow" | "iff" => "⇔",
        "mapsto" => "↦",
        "forall" => "∀",
        "exists" => "∃",
        "nexists" => "∄",
        "neg" | "lnot" => "¬",
        "land" | "wedge" => "∧",
        "lor" | "vee" => "∨",
        "in" => "∈",
        "notin" => "∉",
        "ni" => "∋",
        "subset" => "⊂",
        "subseteq" => "⊆",
        "supset" => "⊃",
        "supseteq" => "⊇",
        "cup" => "∪",
        "cap" => "∩",
        "setminus" => "∖",
        "emptyset" | "varnothing" => "∅",
        "angle" => "∠",
        "perp" => "⊥",
        "parallel" => "∥",
        "hbar" => "ℏ",
        "ell" => "ℓ",
        "Re" => "ℜ",
        "Im" => "ℑ",
        "aleph" => "ℵ",
        "prime" => "′",
        "degree" | "textdegree" => "°",
        "alpha" => "α", "beta" => "β", "gamma" => "γ", "delta" => "δ",
        "epsilon" | "varepsilon" => "ε", "zeta" => "ζ", "eta" => "η",
        "theta" | "vartheta" => "θ", "iota" => "ι", "kappa" => "κ",
        "lambda" => "λ", "mu" => "μ", "nu" => "ν", "xi" => "ξ",
        "pi" | "varpi" => "π", "rho" | "varrho" => "ρ", "sigma" | "varsigma" => "σ",
        "tau" => "τ", "upsilon" => "υ", "phi" | "varphi" => "φ",
        "chi" => "χ", "psi" => "ψ", "omega" => "ω",
        "Gamma" => "Γ", "Delta" => "Δ", "Theta" => "Θ", "Lambda" => "Λ",
        "Xi" => "Ξ", "Pi" => "Π", "Sigma" => "Σ", "Upsilon" => "Υ",
        "Phi" => "Φ", "Psi" => "Ψ", "Omega" => "Ω",
        "sin" => "sin", "cos" => "cos", "tan" => "tan", "cot" => "cot",
        "sec" => "sec", "csc" => "csc", "arcsin" => "arcsin", "arccos" => "arccos",
        "arctan" => "arctan", "sinh" => "sinh", "cosh" => "cosh", "tanh" => "tanh",
        "log" => "log", "ln" => "ln", "exp" => "exp", "lim" => "lim",
        "sup" => "sup", "inf" => "inf", "max" => "max", "min" => "min",
        "det" => "det", "dim" => "dim", "ker" => "ker", "arg" => "arg",
        "deg" => "deg", "gcd" => "gcd", "Pr" => "Pr",
        "quad" | "qquad" => " ",
        "textemdash" => "—", "textendash" => "–",
        "textquotedblleft" => "“", "textquotedblright" => "”",
        "textquoteleft" => "‘", "textquoteright" => "’",
        "textasciicircum" => "^", "textasciitilde" => "~",
        "aa" => "å", "AA" => "Å", "ae" => "æ", "AE" => "Æ",
        "oe" => "œ", "OE" => "Œ", "o" => "ø", "O" => "Ø",
        "ss" => "ß", "l" => "ł", "L" => "Ł", "i" => "ı", "j" => "ȷ",
        "S" => "§", "P" => "¶", "copyright" => "©", "dag" => "†", "ddag" => "‡",
        "pounds" => "£", "euro" => "€", "LaTeX" => "LaTeX", "TeX" => "TeX",
        "and" => " · ",
        _ => return None,
    })
}

fn map_blackboard_char(c: char) -> char {
    match c {
        'C' => 'ℂ', 'H' => 'ℍ', 'N' => 'ℕ', 'P' => 'ℙ',
        'Q' => 'ℚ', 'R' => 'ℝ', 'Z' => 'ℤ',
        _ => c,
    }
}

fn map_calligraphic_char(c: char) -> char {
    match c {
        'A' => '𝒜', 'B' => 'ℬ', 'C' => '𝒞', 'D' => '𝒟', 'E' => 'ℰ',
        'F' => 'ℱ', 'G' => '𝒢', 'H' => 'ℋ', 'I' => 'ℐ', 'J' => '𝒥',
        'K' => '𝒦', 'L' => 'ℒ', 'M' => 'ℳ', 'N' => '𝒩', 'O' => '𝒪',
        'P' => '𝒫', 'Q' => '𝒬', 'R' => 'ℛ', 'S' => '𝒮', 'T' => '𝒯',
        'U' => '𝒰', 'V' => '𝒱', 'W' => '𝒲', 'X' => '𝒳', 'Y' => '𝒴',
        'Z' => '𝒵',
        _ => c,
    }
}

fn map_superscript_char(c: char) -> Option<char> {
    Some(match c {
        '0' => '⁰', '1' => '¹', '2' => '²', '3' => '³', '4' => '⁴',
        '5' => '⁵', '6' => '⁶', '7' => '⁷', '8' => '⁸', '9' => '⁹',
        '+' => '⁺', '-' => '⁻', '=' => '⁼', '(' => '⁽', ')' => '⁾',
        'n' => 'ⁿ', 'i' => 'ⁱ',
        _ => return None,
    })
}

fn map_subscript_char(c: char) -> Option<char> {
    Some(match c {
        '0' => '₀', '1' => '₁', '2' => '₂', '3' => '₃', '4' => '₄',
        '5' => '₅', '6' => '₆', '7' => '₇', '8' => '₈', '9' => '₉',
        '+' => '₊', '-' => '₋', '=' => '₌', '(' => '₍', ')' => '₎',
        'a' => 'ₐ', 'e' => 'ₑ', 'i' => 'ᵢ', 'j' => 'ⱼ', 'k' => 'ₖ',
        'm' => 'ₘ', 'n' => 'ₙ', 'o' => 'ₒ', 'p' => 'ₚ', 'r' => 'ᵣ',
        's' => 'ₛ', 't' => 'ₜ', 'u' => 'ᵤ', 'v' => 'ᵥ', 'x' => 'ₓ',
        _ => return None,
    })
}

fn apply_tex_diacritic(accent: char, base_raw: &str) -> String {
    let t = base_raw.trim();
    let ch = if t == "\\i" {
        'i'
    } else if t == "\\j" {
        'j'
    } else if let Some(c) = t.chars().next() {
        c
    } else {
        return String::new();
    };
    let mapped = match (accent, ch) {
        ('\'', 'a') => 'á', ('\'', 'e') => 'é', ('\'', 'i') => 'í',
        ('\'', 'o') => 'ó', ('\'', 'u') => 'ú', ('\'', 'y') => 'ý',
        ('\'', 'A') => 'Á', ('\'', 'E') => 'É', ('\'', 'I') => 'Í',
        ('\'', 'O') => 'Ó', ('\'', 'U') => 'Ú', ('\'', 'Y') => 'Ý',
        ('\'', 'c') => 'ć', ('\'', 'n') => 'ń', ('\'', 's') => 'ś', ('\'', 'z') => 'ź',
        ('`', 'a') => 'à', ('`', 'e') => 'è', ('`', 'i') => 'ì',
        ('`', 'o') => 'ò', ('`', 'u') => 'ù',
        ('`', 'A') => 'À', ('`', 'E') => 'È', ('`', 'I') => 'Ì',
        ('`', 'O') => 'Ò', ('`', 'U') => 'Ù',
        ('^', 'a') => 'â', ('^', 'e') => 'ê', ('^', 'i') => 'î',
        ('^', 'o') => 'ô', ('^', 'u') => 'û',
        ('^', 'A') => 'Â', ('^', 'E') => 'Ê', ('^', 'I') => 'Î',
        ('^', 'O') => 'Ô', ('^', 'U') => 'Û',
        ('"', 'a') => 'ä', ('"', 'e') => 'ë', ('"', 'i') => 'ï',
        ('"', 'o') => 'ö', ('"', 'u') => 'ü', ('"', 'y') => 'ÿ',
        ('"', 'A') => 'Ä', ('"', 'E') => 'Ë', ('"', 'I') => 'Ï',
        ('"', 'O') => 'Ö', ('"', 'U') => 'Ü',
        ('~', 'a') => 'ã', ('~', 'n') => 'ñ', ('~', 'o') => 'õ',
        ('~', 'A') => 'Ã', ('~', 'N') => 'Ñ', ('~', 'O') => 'Õ',
        ('c', 'c') => 'ç', ('c', 'C') => 'Ç', ('c', 's') => 'ş', ('c', 'S') => 'Ş',
        ('r', 'a') => 'å', ('r', 'A') => 'Å',
        _ => return ch.to_string(),
    };
    mapped.to_string()
}

fn consume_diacritic_arg(s: &str) -> (&str, &str) {
    if let Some((arg, rest)) = read_braced(s) {
        (arg, rest)
    } else if s.starts_with("\\i") || s.starts_with("\\j") {
        (&s[..2], &s[2..])
    } else if let Some(ch) = s.trim_start().chars().next() {
        let t = s.trim_start();
        (&t[..ch.len_utf8()], &t[ch.len_utf8()..])
    } else {
        ("", s)
    }
}

fn convert_tex_math(mut s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    while !s.is_empty() {
        if s.starts_with('%') {
            if let Some(nl) = s.find('\n') {
                s = &s[nl + 1..];
            } else {
                break;
            }
            continue;
        }
        if s.starts_with("\\\\") {
            out.push('\n');
            s = &s[2..];
            continue;
        }
        if s.starts_with('&') {
            if !out.ends_with(' ') && !out.ends_with('\n') {
                out.push(' ');
            }
            s = &s[1..];
            continue;
        }
        if s.starts_with('\n') || s.starts_with('\t') {
            if !out.is_empty() && !out.ends_with(' ') && !out.ends_with('\n') {
                out.push(' ');
            }
            s = &s[1..];
            continue;
        }
        if s.starts_with('^') || s.starts_with('_') {
            let is_sup = s.starts_with('^');
            let rest = &s[1..];
            let (inner, after) = if let Some((br, rem)) = read_braced(rest) {
                (convert_tex_math(br), rem)
            } else if let Some(after_bs) = rest.trim_start().strip_prefix('\\') {
                let clen = after_bs.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(after_bs.len());
                let sym_cmd = &after_bs[..clen];
                let sym_txt = map_tex_symbol(sym_cmd).unwrap_or(sym_cmd);
                (sym_txt.to_string(), &after_bs[clen..])
            } else if let Some(ch) = rest.trim_start().chars().next() {
                let t = rest.trim_start();
                (ch.to_string(), &t[ch.len_utf8()..])
            } else {
                (String::new(), rest)
            };

            let mapped: Option<String> = if is_sup {
                inner.chars().map(map_superscript_char).collect()
            } else {
                inner.chars().map(map_subscript_char).collect()
            };
            if let Some(uni) = mapped {
                out.push_str(&uni);
            } else if inner.chars().count() == 1 {
                out.push(if is_sup { '^' } else { '_' });
                out.push_str(&inner);
            } else {
                out.push(if is_sup { '^' } else { '_' });
                out.push('(');
                out.push_str(&inner);
                out.push(')');
            }
            s = after;
            continue;
        }
        if s.starts_with('\\') {
            let after = &s[1..];
            if let Some(ch) = after.chars().next() {
                if !ch.is_ascii_alphabetic() {
                    match ch {
                        ',' | ':' | ';' | '!' => out.push(' '),
                        '{' | '}' | '%' | '$' | '&' | '#' | '_' | '|' => out.push(ch),
                        _ => {}
                    }
                    s = &after[ch.len_utf8()..];
                    continue;
                }
            }
            let cmd_len = after
                .find(|c: char| !c.is_ascii_alphabetic())
                .unwrap_or(after.len());
            let cmd = &after[..cmd_len];
            let rem = &after[cmd_len..];

            match cmd {
                "label" | "tag" | "nonumber" | "notag" => {
                    if let Some((_, rest)) = read_braced(rem) {
                        s = rest;
                    } else {
                        s = rem;
                    }
                    continue;
                }
                "left" | "right" | "big" | "Big" | "bigg" | "Bigg" => {
                    s = rem.trim_start();
                    if let Some(stripped) = s.strip_prefix('.') {
                        s = stripped;
                    }
                    continue;
                }
                "text" | "mbox" | "textrm" | "mathrm" | "mathbf" | "boldsymbol" | "bm"
                | "operatorname" | "mathit" | "mathsf" => {
                    if let Some((arg, rest)) = read_braced(rem) {
                        out.push_str(&convert_tex_math(arg));
                        s = rest;
                        continue;
                    }
                }
                "mathbb" => {
                    if let Some((arg, rest)) = read_braced(rem) {
                        for c in arg.chars() {
                            out.push(map_blackboard_char(c));
                        }
                        s = rest;
                        continue;
                    }
                }
                "mathcal" | "mathscr" => {
                    if let Some((arg, rest)) = read_braced(rem) {
                        for c in arg.chars() {
                            out.push(map_calligraphic_char(c));
                        }
                        s = rest;
                        continue;
                    }
                }
                "bar" | "overline" | "hat" | "vec" | "tilde" => {
                    if let Some((arg, rest)) = read_braced(rem) {
                        let inner = convert_tex_math(arg);
                        if inner.chars().count() == 1 {
                            let comb = match cmd {
                                "hat" => '\u{0302}',
                                "vec" => '\u{20D7}',
                                "tilde" => '\u{0303}',
                                _ => '\u{0304}',
                            };
                            out.push_str(&inner);
                            out.push(comb);
                        } else {
                            out.push_str(&format!("{cmd}({inner})"));
                        }
                        s = rest;
                        continue;
                    }
                }
                "frac" | "dfrac" | "tfrac" => {
                    if let Some((num, r1)) = read_braced(rem) {
                        if let Some((den, r2)) = read_braced(r1) {
                            let n = convert_tex_math(num);
                            let d = convert_tex_math(den);
                            if n.chars().count() <= 2 && !n.contains(' ') {
                                out.push_str(&n);
                            } else {
                                out.push('(');
                                out.push_str(&n);
                                out.push(')');
                            }
                            out.push('/');
                            if d.chars().count() <= 2 && !d.contains(' ') {
                                out.push_str(&d);
                            } else {
                                out.push('(');
                                out.push_str(&d);
                                out.push(')');
                            }
                            s = r2;
                            continue;
                        }
                    }
                }
                "sqrt" => {
                    let (rem_opt, opt) = skip_optional_bracket(rem);
                    if let Some((arg, rest)) = read_braced(rem_opt) {
                        let inner = convert_tex_math(arg);
                        if let Some(root) = opt {
                            for rc in root.trim().chars() {
                                out.push(map_superscript_char(rc).unwrap_or(rc));
                            }
                        }
                        out.push('√');
                        if inner.chars().count() == 1 {
                            out.push_str(&inner);
                        } else {
                            out.push('(');
                            out.push_str(&inner);
                            out.push(')');
                        }
                        s = rest;
                        continue;
                    }
                }
                _ => {
                    if let Some(sym) = map_tex_symbol(cmd) {
                        out.push_str(sym);
                    }
                    s = rem;
                    continue;
                }
            }
        }
        if s.starts_with('{') {
            if let Some((inner, rest)) = read_braced(s) {
                out.push_str(&convert_tex_math(inner));
                s = rest;
                continue;
            }
        }
        let ch = s.chars().next().unwrap();
        out.push(ch);
        s = &s[ch.len_utf8()..];
    }

    let mut cleaned = String::with_capacity(out.len());
    let mut prev_space = false;
    for ch in out.chars() {
        if ch == ' ' {
            if !prev_space {
                cleaned.push(' ');
                prev_space = true;
            }
        } else {
            prev_space = false;
            cleaned.push(ch);
        }
    }
    cleaned.trim().to_string()
}

fn is_math_env(env: &str) -> bool {
    matches!(
        env,
        "equation" | "equation*" | "align" | "align*" | "aligned"
            | "gather" | "gather*" | "eqnarray" | "eqnarray*"
            | "multline" | "multline*" | "displaymath" | "math"
    )
}

fn push_tex_math(expr: &str, st: StyleState, is_display: bool, b: &mut DocBuilder) {
    let converted = convert_tex_math(expr);
    if converted.is_empty() {
        return;
    }
    let mut mst = st;
    mst.font = FontFamily::NewCMMath;
    if is_display {
        if !b.text.is_empty() && !b.text.ends_with('\n') {
            b.push_char('\n', st);
        }
        b.push_str(&converted, mst);
        if !b.text.ends_with('\n') {
            b.push_char('\n', st);
        }
    } else {
        b.push_str(&converted, mst);
    }
}

fn find_unescaped_char(s: &str, needle: char) -> Option<usize> {
    let mut escaped = false;
    for (i, ch) in s.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
        } else if ch == needle {
            return Some(i);
        }
    }
    None
}

fn find_matching_env_end<'a>(body: &'a str, env: &str) -> Option<(&'a str, &'a str)> {
    let begin_tag = format!("\\begin{{{env}}}");
    let end_tag = format!("\\end{{{env}}}");
    let mut depth = 1usize;
    let mut pos = 0usize;
    while pos < body.len() {
        let rest = &body[pos..];
        let next_b = rest.find(&begin_tag);
        let next_e = rest.find(&end_tag);
        match (next_b, next_e) {
            (_, None) => return None,
            (Some(b_off), Some(e_off)) if b_off < e_off => {
                depth += 1;
                pos += b_off + begin_tag.len();
            }
            (_, Some(e_off)) => {
                depth -= 1;
                let abs_end = pos + e_off;
                if depth == 0 {
                    return Some((&body[..abs_end], &body[abs_end + end_tag.len()..]));
                }
                pos = abs_end + end_tag.len();
            }
        }
    }
    None
}

fn try_embed_tex_plate(rel_path: &str, ctx: &mut TexImportCtx<'_>) -> bool {
    let Some(base_dir) = ctx.base_dir else {
        return false;
    };
    let clean = rel_path.trim().trim_matches('"');
    if clean.is_empty() {
        return false;
    }
    let rel = std::path::Path::new(clean);
    if rel.is_absolute() {
        return false;
    }
    let mut candidates = vec![base_dir.join(rel)];
    if rel.extension().is_none() {
        for ext in ["png", "jpg", "jpeg"] {
            candidates.push(base_dir.join(format!("{clean}.{ext}")));
        }
    }
    for cand in candidates {
        if let Ok(meta) = std::fs::metadata(&cand) {
            if meta.is_file() && meta.len() <= 16 * 1024 * 1024 {
                if let Ok(bytes) = std::fs::read(&cand) {
                    if let Ok((pixels, w, h)) = decode_plate_image(&bytes) {
                        let pw = (w as f32).min(420.0);
                        let ph = pw * (h as f32 / w.max(1) as f32);
                        let pid = ctx.b.next_plate_id;
                        ctx.b.next_plate_id += 1;
                        ctx.b.plates.push(EmbeddedPlate {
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
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn render_tex_maketitle(st: StyleState, ctx: &mut TexImportCtx<'_>) {
    if let Some(t) = ctx.title.take() {
        if !ctx.b.text.is_empty() && !ctx.b.text.ends_with('\n') {
            ctx.b.push_char('\n', st);
        }
        ctx.b.set_current_para_align(TextAlign::Center);
        let mut tst = st;
        tst.bold = true;
        tst.size_pt = 22.0;
        parse_tex_slice(t.trim(), tst, TextAlign::Center, ctx);
        ctx.b.push_char('\n', st);
    }
    if let Some(a) = ctx.author.take() {
        ctx.b.set_current_para_align(TextAlign::Center);
        parse_tex_slice(a.trim(), st, TextAlign::Center, ctx);
        ctx.b.push_char('\n', st);
    }
    if let Some(d) = ctx.date.take() {
        let dt = d.trim();
        if !dt.is_empty() && dt != "\\today" {
            ctx.b.set_current_para_align(TextAlign::Center);
            parse_tex_slice(dt, st, TextAlign::Center, ctx);
            ctx.b.push_char('\n', st);
        }
    }
}

fn parse_tex_slice(
    mut s: &str,
    st: StyleState,
    cur_align: TextAlign,
    ctx: &mut TexImportCtx<'_>,
) {
    while !s.is_empty() {
        if s.starts_with('%') {
            if let Some(nl) = s.find('\n') {
                s = &s[nl + 1..];
            } else {
                break;
            }
            continue;
        }
        if s.starts_with("\n\n") {
            while s.starts_with('\n') {
                s = &s[1..];
            }
            if !ctx.b.text.is_empty() && !ctx.b.text.ends_with('\n') {
                ctx.b.push_char('\n', st);
                ctx.b.set_current_para_align(cur_align);
            }
            continue;
        }
        if s.starts_with('\n') {
            if !ctx.b.text.is_empty() && !ctx.b.text.ends_with('\n') && !ctx.b.text.ends_with(' ') {
                ctx.b.push_char(' ', st);
            }
            s = &s[1..];
            continue;
        }
        if s.starts_with("$$") {
            let rest = &s[2..];
            if let Some(end) = rest.find("$$") {
                push_tex_math(&rest[..end], st, true, ctx.b);
                s = &rest[end + 2..];
                continue;
            }
        }
        if s.starts_with('$') {
            let rest = &s[1..];
            if let Some(end) = find_unescaped_char(rest, '$') {
                push_tex_math(&rest[..end], st, false, ctx.b);
                s = &rest[end + 1..];
                continue;
            }
        }
        if let Some(rest) = s.strip_prefix("\\[") {
            if let Some(end) = rest.find("\\]") {
                push_tex_math(&rest[..end], st, true, ctx.b);
                s = &rest[end + 2..];
                continue;
            }
        }
        if let Some(rest) = s.strip_prefix("\\(") {
            if let Some(end) = rest.find("\\)") {
                push_tex_math(&rest[..end], st, false, ctx.b);
                s = &rest[end + 2..];
                continue;
            }
        }
        if ctx.in_tabular && s.starts_with('&') {
            let sep = if ctx.b.text.ends_with(' ') { " |  " } else { "  |  " };
            ctx.b.push_str(sep, st);
            s = s[1..].trim_start_matches(' ');
            continue;
        }
        if let Some(rest) = s.strip_prefix("---") {
            ctx.b.push_char('—', st);
            s = rest;
            continue;
        }
        if let Some(rest) = s.strip_prefix("--") {
            ctx.b.push_char('–', st);
            s = rest;
            continue;
        }
        if let Some(rest) = s.strip_prefix("``") {
            ctx.b.push_char('“', st);
            s = rest;
            continue;
        }
        if let Some(rest) = s.strip_prefix("''") {
            ctx.b.push_char('”', st);
            s = rest;
            continue;
        }
        if let Some(rest) = s.strip_prefix('~') {
            ctx.b.push_char(' ', st);
            s = rest;
            continue;
        }
        if s.starts_with('\\') {
            let after = &s[1..];
            if let Some(rem) = after.strip_prefix('\\') {
                let (after_opt, _) = skip_optional_bracket(rem);
                ctx.b.push_char('\n', st);
                ctx.b.set_current_para_align(cur_align);
                s = after_opt.trim_start_matches(' ');
                continue;
            }
            if let Some(rest) = after.strip_prefix("begin{") {
                if let Some(end) = rest.find('}') {
                    let env = &rest[..end];
                    let body_after = &rest[end + 1..];
                    if let Some((mut inner, after_env)) = find_matching_env_end(body_after, env) {
                        if is_math_env(env) {
                            push_tex_math(inner, st, true, ctx.b);
                            s = after_env;
                            continue;
                        }
                        if matches!(env, "verbatim" | "lstlisting") {
                            if env == "lstlisting" {
                                (inner, _) = skip_optional_bracket(inner);
                            }
                            if !ctx.b.text.is_empty() && !ctx.b.text.ends_with('\n') {
                                ctx.b.push_char('\n', st);
                            }
                            let mut mst = st;
                            mst.font = FontFamily::JetBrainsMono;
                            ctx.b.push_str(inner.trim_matches('\n'), mst);
                            ctx.b.push_char('\n', st);
                            s = after_env;
                            continue;
                        }
                        if matches!(env, "figure" | "figure*" | "table" | "table*") {
                            (inner, _) = skip_optional_bracket(inner);
                        } else if env == "minipage" {
                            (inner, _) = skip_optional_bracket(inner);
                            if let Some((_, r)) = read_braced(inner) {
                                inner = r;
                            }
                        } else if env == "thebibliography" {
                            if let Some((_, r)) = read_braced(inner) {
                                inner = r;
                            }
                        } else if matches!(env, "tabular" | "tabular*" | "longtable" | "array") {
                            (inner, _) = skip_optional_bracket(inner);
                            if env == "tabular*" {
                                if let Some((_, r)) = read_braced(inner) {
                                    inner = r;
                                }
                            }
                            if let Some((_, r)) = read_braced(inner) {
                                inner = r;
                            }
                        } else if env == "tabularx" {
                            if let Some((_, r1)) = read_braced(inner) {
                                (inner, _) = skip_optional_bracket(r1);
                                if let Some((_, r2)) = read_braced(inner) {
                                    inner = r2;
                                }
                            }
                        }

                        if env == "abstract" {
                            if !ctx.b.text.is_empty() && !ctx.b.text.ends_with('\n') {
                                ctx.b.push_char('\n', st);
                            }
                            let mut hst = st;
                            hst.bold = true;
                            hst.size_pt = 18.0;
                            ctx.b.push_str("Abstract\n", hst);
                        } else if env == "thebibliography" {
                            if !ctx.b.text.is_empty() && !ctx.b.text.ends_with('\n') {
                                ctx.b.push_char('\n', st);
                            }
                            let mut hst = st;
                            hst.bold = true;
                            hst.size_pt = 18.0;
                            ctx.b.push_str("References\n", hst);
                        }

                        let pushed_list = match env {
                            "itemize" => {
                                ctx.list_stack.push(TexListKind::Itemize);
                                true
                            }
                            "enumerate" => {
                                ctx.list_stack.push(TexListKind::Enumerate(1));
                                true
                            }
                            "thebibliography" => {
                                ctx.list_stack.push(TexListKind::Bibliography);
                                true
                            }
                            _ => false,
                        };
                        let prev_tabular = ctx.in_tabular;
                        if matches!(env, "tabular" | "tabular*" | "tabularx" | "longtable") {
                            ctx.in_tabular = true;
                        }

                        let next_align = match env {
                            "center" => TextAlign::Center,
                            "flushright" => TextAlign::Right,
                            _ => cur_align,
                        };
                        if !ctx.b.text.is_empty() && !ctx.b.text.ends_with('\n') {
                            ctx.b.push_char('\n', st);
                        }
                        ctx.b.set_current_para_align(next_align);
                        parse_tex_slice(inner.trim(), st, next_align, ctx);
                        if !ctx.b.text.ends_with('\n') {
                            ctx.b.push_char('\n', st);
                        }

                        ctx.in_tabular = prev_tabular;
                        if pushed_list {
                            ctx.list_stack.pop();
                        }
                        s = after_env;
                        continue;
                    }
                }
            }

            if let Some(first) = after.chars().next() {
                match first {
                    ',' | ':' | ';' | ' ' => {
                        ctx.b.push_char(' ', st);
                        s = &after[first.len_utf8()..];
                        continue;
                    }
                    '!' => {
                        s = &after[1..];
                        continue;
                    }
                    '&' | '%' | '$' | '#' | '_' | '{' | '}' => {
                        ctx.b.push_char(first, st);
                        s = &after[1..];
                        continue;
                    }
                    '\'' | '`' | '^' | '"' | '~' | '=' => {
                        let (arg, rest) = consume_diacritic_arg(&after[1..]);
                        let uni = apply_tex_diacritic(first, arg);
                        ctx.b.push_str(&uni, st);
                        s = rest;
                        continue;
                    }
                    _ => {}
                }
            }

            let cmd_len = after
                .find(|c: char| !c.is_ascii_alphabetic() && c != '*')
                .unwrap_or(after.len());
            let cmd = &after[..cmd_len];
            let rem = &after[cmd_len..];

            match cmd {
                "c" | "r" => {
                    if let Some((arg, rest)) = read_braced(rem) {
                        let accent = cmd.chars().next().unwrap();
                        ctx.b.push_str(&apply_tex_diacritic(accent, arg), st);
                        s = rest;
                        continue;
                    }
                }
                "maketitle" => {
                    render_tex_maketitle(st, ctx);
                    s = rem.trim_start_matches(' ');
                    continue;
                }
                "label" | "bibliographystyle" | "bibliography" | "pagestyle" | "thispagestyle"
                | "hypersetup" | "vspace" | "vspace*" | "hspace" | "hspace*" | "cline" => {
                    let (rem_opt, _) = skip_optional_bracket(rem);
                    if let Some((_, rest)) = read_braced(rem_opt) {
                        s = rest;
                        continue;
                    }
                }
                "cmidrule" => {
                    let mut r = rem.trim_start();
                    if let Some(end) = tex_group_end(r, '(', ')') {
                        r = &r[end + 1..];
                    }
                    if let Some((_, rest)) = read_braced(r) {
                        s = rest;
                        continue;
                    }
                }
                "setlength" | "addtolength" | "renewcommand" | "newcommand" | "providecommand" => {
                    if let Some((_, r1)) = read_braced(rem) {
                        let (r1_opt, _) = skip_optional_bracket(r1);
                        if let Some((_, r2)) = read_braced(r1_opt) {
                            s = r2;
                            continue;
                        }
                        s = r1;
                        continue;
                    }
                }
                "includegraphics" => {
                    let (rem_opt, _) = skip_optional_bracket(rem);
                    if let Some((path_arg, rest)) = read_braced(rem_opt) {
                        let embedded = try_embed_tex_plate(path_arg, ctx);
                        if !embedded {
                            if !ctx.b.text.is_empty() && !ctx.b.text.ends_with('\n') {
                                ctx.b.push_char('\n', st);
                            }
                            let mut cst = st;
                            cst.italic = true;
                            ctx.b.push_str(&format!("[Image: {}]\n", path_arg.trim()), cst);
                        }
                        s = rest;
                        continue;
                    }
                }
                "url" => {
                    if let Some((u, rest)) = read_braced(rem) {
                        let mut ust = st;
                        ust.font = FontFamily::JetBrainsMono;
                        ctx.b.push_str(u.trim(), ust);
                        s = rest;
                        continue;
                    }
                }
                "href" => {
                    if let Some((_, r1)) = read_braced(rem) {
                        if let Some((display, rest)) = read_braced(r1) {
                            parse_tex_slice(display, st, cur_align, ctx);
                            s = rest;
                            continue;
                        }
                    }
                }
                "ref" | "eqref" | "pageref" | "autoref" | "cref" | "Cref" => {
                    if let Some((key, rest)) = read_braced(rem) {
                        let k = key.trim();
                        if !k.is_empty() {
                            if cmd == "eqref" {
                                ctx.b.push_str(&format!("({k})"), st);
                            } else {
                                ctx.b.push_str(&format!("[{k}]"), st);
                            }
                        }
                        s = rest;
                        continue;
                    }
                }
                "cite" | "citep" | "citet" | "citeauthor" | "citeyear" => {
                    let (rem_opt, _) = skip_optional_bracket(rem);
                    if let Some((arg, rest)) = read_braced(rem_opt) {
                        let clean_cite = arg.trim();
                        if !clean_cite.is_empty() {
                            ctx.b.push_char('[', st);
                            ctx.b.push_str(clean_cite, st);
                            ctx.b.push_char(']', st);
                        }
                        s = rest;
                        continue;
                    }
                }
                "caption" | "caption*" => {
                    let (rem_opt, _) = skip_optional_bracket(rem);
                    if let Some((arg, rest)) = read_braced(rem_opt) {
                        if !ctx.b.text.is_empty() && !ctx.b.text.ends_with('\n') {
                            ctx.b.push_char('\n', st);
                        }
                        let mut cst = st;
                        cst.italic = true;
                        ctx.b.push_str("Caption: ", cst);
                        parse_tex_slice(arg, cst, cur_align, ctx);
                        if !ctx.b.text.ends_with('\n') {
                            ctx.b.push_char('\n', st);
                        }
                        s = rest;
                        continue;
                    }
                }
                "footnote" => {
                    let (rem_opt, _) = skip_optional_bracket(rem);
                    if let Some((arg, rest)) = read_braced(rem_opt) {
                        ctx.b.push_str(" [", st);
                        parse_tex_slice(arg, st, cur_align, ctx);
                        ctx.b.push_char(']', st);
                        s = rest;
                        continue;
                    }
                }
                "thanks" => {
                    if let Some((arg, rest)) = read_braced(rem) {
                        ctx.b.push_str(" (", st);
                        parse_tex_slice(arg, st, cur_align, ctx);
                        ctx.b.push_char(')', st);
                        s = rest;
                        continue;
                    }
                }
                "paragraph" | "paragraph*" | "subparagraph" | "subparagraph*" => {
                    let (rem_opt, _) = skip_optional_bracket(rem);
                    if let Some((arg, rest)) = read_braced(rem_opt) {
                        if !ctx.b.text.is_empty() && !ctx.b.text.ends_with('\n') {
                            ctx.b.push_char('\n', st);
                        }
                        let mut pst = st;
                        pst.bold = true;
                        parse_tex_slice(arg, pst, cur_align, ctx);
                        ctx.b.push_str("  ", st);
                        s = rest.trim_start_matches(' ');
                        continue;
                    }
                }
                "textbf" | "title" | "chapter" | "chapter*" | "section" | "section*"
                | "subsection" | "subsection*" | "subsubsection" | "subsubsection*" => {
                    let (rem_opt, _) = if cmd == "textbf" {
                        (rem, None)
                    } else {
                        skip_optional_bracket(rem)
                    };
                    if let Some((arg, rest)) = read_braced(rem_opt) {
                        let mut nst = st;
                        nst.bold = true;
                        if cmd.starts_with("title")
                            || cmd.starts_with("chapter")
                            || cmd.starts_with("section")
                        {
                            nst.size_pt = 22.0;
                        } else if cmd.starts_with("subsection") {
                            nst.size_pt = 18.0;
                        }
                        if cmd != "textbf" && !ctx.b.text.is_empty() && !ctx.b.text.ends_with('\n') {
                            ctx.b.push_char('\n', st);
                        }
                        parse_tex_slice(arg, nst, cur_align, ctx);
                        if cmd != "textbf" && !ctx.b.text.ends_with('\n') {
                            ctx.b.push_char('\n', st);
                        }
                        s = rest;
                        continue;
                    }
                }
                "textit" | "emph" | "textsl" => {
                    if let Some((arg, rest)) = read_braced(rem) {
                        let mut nst = st;
                        nst.italic = true;
                        parse_tex_slice(arg, nst, cur_align, ctx);
                        s = rest;
                        continue;
                    }
                }
                "texttt" => {
                    if let Some((arg, rest)) = read_braced(rem) {
                        let mut nst = st;
                        nst.font = FontFamily::JetBrainsMono;
                        parse_tex_slice(arg, nst, cur_align, ctx);
                        s = rest;
                        continue;
                    }
                }
                "text" | "mbox" | "textrm" | "mathrm" | "textsc" | "textsf" | "underline" => {
                    if let Some((arg, rest)) = read_braced(rem) {
                        parse_tex_slice(arg, st, cur_align, ctx);
                        s = rest;
                        continue;
                    }
                }
                "mathbf" | "mathcal" | "mathbb" => {
                    let mut mst = st;
                    mst.font = FontFamily::NewCMMath;
                    if let Some((arg, rest)) = read_braced(rem) {
                        let converted = match cmd {
                            "mathbb" => arg.chars().map(map_blackboard_char).collect(),
                            "mathcal" => arg.chars().map(map_calligraphic_char).collect(),
                            _ => convert_tex_math(arg),
                        };
                        if cmd == "mathbf" {
                            mst.bold = true;
                        }
                        ctx.b.push_str(&converted, mst);
                        s = rest;
                        continue;
                    }
                }
                "bar" | "hat" | "vec" | "tilde" => {
                    if let Some((arg, rest)) = read_braced(rem) {
                        let mut mst = st;
                        mst.font = FontFamily::NewCMMath;
                        let comb = match cmd {
                            "bar" => '\u{0304}',
                            "hat" => '\u{0302}',
                            "vec" => '\u{20D7}',
                            _ => '\u{0303}',
                        };
                        let inner = convert_tex_math(arg);
                        if inner.chars().count() == 1 {
                            ctx.b.push_str(&inner, mst);
                            ctx.b.push_char(comb, mst);
                        } else {
                            ctx.b.push_str(&format!("{cmd}({inner})"), mst);
                        }
                        s = rest;
                        continue;
                    }
                }
                "textcolor" => {
                    let (rem_opt, _) = skip_optional_bracket(rem);
                    if let Some((hex, rest1)) = read_braced(rem_opt) {
                        if let Some((arg, rest2)) = read_braced(rest1) {
                            let mut nst = st;
                            if let Ok(rgb) =
                                u32::from_str_radix(hex.trim().trim_start_matches('#'), 16)
                            {
                                nst.color = rgb & 0x00FF_FFFF;
                            }
                            parse_tex_slice(arg, nst, cur_align, ctx);
                            s = rest2;
                            continue;
                        }
                    }
                }
                "bibitem" => {
                    let (rem_opt, opt_lbl) = skip_optional_bracket(rem);
                    if let Some((_, rest)) = read_braced(rem_opt) {
                        if !ctx.b.text.is_empty() && !ctx.b.text.ends_with('\n') {
                            ctx.b.push_char('\n', st);
                        }
                        ctx.bib_counter += 1;
                        let label = match opt_lbl {
                            Some(l) if !l.trim().is_empty() => format!("[{}] ", l.trim()),
                            _ => format!("[{}] ", ctx.bib_counter),
                        };
                        ctx.b.push_str(&label, st);
                        s = rest.trim_start_matches(' ');
                        continue;
                    }
                }
                "item" => {
                    let (rem_opt, opt_lbl) = skip_optional_bracket(rem);
                    if !ctx.b.text.is_empty() && !ctx.b.text.ends_with('\n') {
                        ctx.b.push_char('\n', st);
                    }
                    if let Some(lbl) = opt_lbl {
                        ctx.b.push_str(&format!("{} ", lbl.trim()), st);
                    } else {
                        match ctx.list_stack.last_mut() {
                            Some(TexListKind::Enumerate(n)) => {
                                ctx.b.push_str(&format!("{n}. "), st);
                                *n += 1;
                            }
                            Some(TexListKind::Bibliography) => {
                                ctx.bib_counter += 1;
                                ctx.b.push_str(&format!("[{}] ", ctx.bib_counter), st);
                            }
                            _ => ctx.b.push_str("• ", st),
                        }
                    }
                    s = rem_opt.trim_start_matches(' ');
                    continue;
                }
                "centering" => {
                    ctx.b.set_current_para_align(TextAlign::Center);
                    s = rem.trim_start_matches(' ');
                    continue;
                }
                "raggedleft" => {
                    ctx.b.set_current_para_align(TextAlign::Right);
                    s = rem.trim_start_matches(' ');
                    continue;
                }
                "raggedright" => {
                    ctx.b.set_current_para_align(TextAlign::Left);
                    s = rem.trim_start_matches(' ');
                    continue;
                }
                "par" | "newpage" | "clearpage" | "cleardoublepage" | "pagebreak" => {
                    if !ctx.b.text.is_empty() && !ctx.b.text.ends_with('\n') {
                        ctx.b.push_char('\n', st);
                    }
                    s = rem.trim_start_matches(' ');
                    continue;
                }
                "tiny" | "scriptsize" | "footnotesize" | "small" | "normalsize" | "large"
                | "Large" | "LARGE" | "huge" | "Huge" | "noindent" | "indent" | "smallskip"
                | "medskip" | "bigskip" | "tableofcontents" | "listoffigures" | "listoftables"
                | "hfill" | "vfill" | "hline" | "toprule" | "midrule" | "bottomrule"
                | "protect" | "relax" | "bfseries" | "itshape" | "ttfamily" | "scshape" => {
                    s = rem.trim_start_matches(' ');
                    continue;
                }
                "textbackslash" => {
                    let rest = rem.strip_prefix("{}").unwrap_or(rem);
                    ctx.b.push_char('\\', st);
                    s = rest;
                    continue;
                }
                _ => {
                    if let Some(sym) = map_tex_symbol(cmd) {
                        let mut mst = st;
                        let is_text_sym = matches!(
                            cmd,
                            "textemdash" | "textendash" | "textquotedblleft" | "textquotedblright"
                                | "textquoteleft" | "textquoteright" | "textasciicircum"
                                | "textasciitilde" | "textbullet" | "aa" | "AA" | "ae" | "AE"
                                | "oe" | "OE" | "o" | "O" | "ss" | "l" | "L" | "i" | "j"
                                | "S" | "P" | "copyright" | "dag" | "ddag" | "pounds" | "euro"
                                | "LaTeX" | "TeX" | "and" | "quad" | "qquad" | "ldots" | "dots"
                        );
                        if !is_text_sym {
                            mst.font = FontFamily::NewCMMath;
                        }
                        ctx.b.push_str(sym, mst);
                        s = if rem.starts_with("{}") { &rem[2..] } else { rem };
                    } else {
                        s = rem;
                    }
                    continue;
                }
            }
        }
        if s.starts_with('{') {
            if let Some((inner, rest)) = read_braced(s) {
                let mut nst = st;
                let mut trimmed_inner = inner;
                loop {
                    if let Some(r) = trimmed_inner
                        .strip_prefix("\\Large ")
                        .or_else(|| trimmed_inner.strip_prefix("\\LARGE "))
                        .or_else(|| trimmed_inner.strip_prefix("\\huge "))
                        .or_else(|| trimmed_inner.strip_prefix("\\Huge "))
                    {
                        nst.size_pt = 22.0;
                        trimmed_inner = r.trim_start_matches(' ');
                    } else if let Some(r) = trimmed_inner.strip_prefix("\\large ") {
                        nst.size_pt = 18.0;
                        trimmed_inner = r.trim_start_matches(' ');
                    } else if let Some(r) = trimmed_inner
                        .strip_prefix("\\bfseries ")
                        .or_else(|| trimmed_inner.strip_prefix("\\bf "))
                    {
                        nst.bold = true;
                        trimmed_inner = r.trim_start_matches(' ');
                    } else if let Some(r) = trimmed_inner
                        .strip_prefix("\\itshape ")
                        .or_else(|| trimmed_inner.strip_prefix("\\it "))
                        .or_else(|| trimmed_inner.strip_prefix("\\em "))
                    {
                        nst.italic = true;
                        trimmed_inner = r.trim_start_matches(' ');
                    } else if let Some(r) = trimmed_inner
                        .strip_prefix("\\ttfamily ")
                        .or_else(|| trimmed_inner.strip_prefix("\\tt "))
                    {
                        nst.font = FontFamily::JetBrainsMono;
                        trimmed_inner = r.trim_start_matches(' ');
                    } else if let Some(r) = trimmed_inner
                        .strip_prefix("\\small ")
                        .or_else(|| trimmed_inner.strip_prefix("\\footnotesize "))
                        .or_else(|| trimmed_inner.strip_prefix("\\scriptsize "))
                        .or_else(|| trimmed_inner.strip_prefix("\\tiny "))
                        .or_else(|| trimmed_inner.strip_prefix("\\normalsize "))
                        .or_else(|| trimmed_inner.strip_prefix("\\scshape "))
                    {
                        trimmed_inner = r.trim_start_matches(' ');
                    } else {
                        break;
                    }
                }
                parse_tex_slice(trimmed_inner, nst, cur_align, ctx);
                s = rest;
                continue;
            }
        }
        let Some(ch) = s.chars().next() else {
            break;
        };
        ctx.b.push_char(ch, st);
        s = &s[ch.len_utf8()..];
    }
}
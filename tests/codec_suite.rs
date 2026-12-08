use std::path::Path;
use std::sync::Arc;
use the_scribe::nodes::codec::{self, DecodedDocument};
use the_scribe::nodes::editor::desk::TextAlign;
use the_scribe::nodes::editor::richtext::{
    AttributedBuffer, EmbeddedPlate, FontFamily, Foundry, ImageWrapMode, TextRun,
};
use the_scribe::nodes::editor::session::{DocFormat, MarginProfile};

fn make_sample_doc(with_plate: bool) -> DecodedDocument {
    let mut text = String::new();
    let mut runs = Vec::new();
    let mut aligns = Vec::new();

    let push = |text: &mut String, runs: &mut Vec<TextRun>, s: &str, font: FontFamily, size_pt: f32, color: u32, bold: bool, italic: bool| {
        let start = text.len();
        text.push_str(s);
        runs.push(TextRun {
            start,
            end: text.len(),
            font_family: font,
            size_pt,
            color,
            is_bold: bold,
            is_italic: italic,
        });
    };

    aligns.push((0, TextAlign::Left));
    push(&mut text, &mut runs, "Heading One\n", FontFamily::Spectral, 22.0, 0x001A_1A1A, true, false);
    push(&mut text, &mut runs, "Subhead Two\n", FontFamily::Spectral, 18.0, 0x001A_1A1A, true, false);
    push(&mut text, &mut runs, "Carets ^ and tildes ~ & 100% $5 #1 _x {braces}\n", FontFamily::Spectral, 16.0, 0x001A_1A1A, false, false);
    push(&mut text, &mut runs, "Péché math: ", FontFamily::Spectral, 16.0, 0x001A_1A1A, false, true);
    push(&mut text, &mut runs, "α + β ≤ γ, x² + y₂ ∈ ℝ, ∀x ∃y ⇒ √(a+b)\n", FontFamily::NewCMMath, 16.0, 0x001A_1A1A, false, false);
    push(&mut text, &mut runs, "Nested \\frac{1}{x^{2}} and \\sqrt{a^{2}+b^{2}}.\n", FontFamily::NewCMMath, 16.0, 0x001A_1A1A, false, false);
    push(&mut text, &mut runs, "1. Step alpha\n", FontFamily::Spectral, 16.0, 0x001A_1A1A, false, false);
    push(&mut text, &mut runs, "• Bullet item\n", FontFamily::Spectral, 16.0, 0x001A_1A1A, false, false);

    let center_off = text.len();
    aligns.push((center_off, TextAlign::Center));
    push(&mut text, &mut runs, "Centered Finale", FontFamily::JetBrainsMono, 14.0, 0x008B_0000, false, false);

    let plates = if with_plate {
        vec![EmbeddedPlate {
            id: 1,
            page_index: 0,
            rel_x: 20.0,
            rel_y: 40.0,
            width: 64.0,
            height: 64.0,
            wrap: ImageWrapMode::BlockCenter,
            pixels: Arc::from(vec![0xFFFF_B942u32; 8 * 8]),
            img_w: 8,
            img_h: 8,
        }]
    } else {
        Vec::new()
    };

    let mut doc = DecodedDocument {
        title: "ScribeSample".to_string(),
        format: DocFormat::VaultCodex,
        buffer: AttributedBuffer {
            text,
            runs,
            paragraph_aligns: aligns,
        },
        plates,
        margin_profile: MarginProfile::IsoWriting,
        margins_mm: (20.0, 20.0, 20.0, 20.0),
        layout_paper_w_px: Some(720.0),
    };
    doc.normalize();
    doc
}

#[test]
fn round_trip_all_formats_and_plates() {
    let foundry = Foundry::load();
    let doc = make_sample_doc(true);

    for fmt in [
        DocFormat::VaultCodex,
        DocFormat::PlainText,
        DocFormat::Markdown,
        DocFormat::Docx,
        DocFormat::Odt,
        DocFormat::PdfA2b,
    ] {
        let bytes = codec::export_to_bytes(&doc, fmt, &foundry).expect("export failed");
        let reopened = codec::open_from_bytes("roundtrip".to_string(), fmt, &bytes).expect("reopen failed");
        assert!(reopened.buffer.text.contains("Heading One"), "missing heading for {fmt:?}");
        assert!(reopened.buffer.text.contains("Step alpha"), "missing list item for {fmt:?}");
        if fmt == DocFormat::VaultCodex || fmt == DocFormat::PdfA2b {
            assert_eq!(reopened.buffer.text, doc.buffer.text, "lossless text mismatch for {fmt:?}");
            assert_eq!(reopened.plates.len(), 1, "plate missing for {fmt:?}");
            assert_eq!((reopened.plates[0].img_w, reopened.plates[0].img_h), (8, 8));
        } else if fmt != DocFormat::PlainText {
            assert_eq!(reopened.plates.len(), 1, "plate missing for {fmt:?}");
        }
    }
}

#[test]
fn latex_academic_torture_test() {
    let tex = r#"
\documentclass[11pt]{article}
% \usepackage[margin=6.0cm]{geometry}
\usepackage[margin=2.2cm]{geometry}
\title{Sovereign \textbf{Codex} Verification}
\author{E. Martin\thanks{ENMEI CORP} \and N. Architect}
\date{2026}
\begin{document}
\maketitle
\begin{abstract}
We verify $\alpha + \beta \in \mathbb{R}^{n}$ and $\sqrt{a^{2} + b^{2}}$.
\end{abstract}
\section{Methodology}
\paragraph{Diacritics.} P\'ech\'e, Gr\"unwald, na\"{\i}ve, fa\c{c}ade --- en--dash ``quotes'' and Fig.~\ref{fig:1}.
Link: \href{https://example.invalid/secret_url}{Official Portal} and \url{https://enmeicorp.pages.dev/} plus \eqref{eq:main}\footnote{Verified note.}.
\begin{enumerate}
\item First item.
\item Second item.
\end{enumerate}
\begin{figure}[htbp]
\centering
\caption{Convergence trace.}
\end{figure}
\begin{table}[htbp]
\centering
\begin{tabularx}{\linewidth}{lcc}
\toprule
Metric & Value & Unit \\
\midrule
$\rho(A)$ & $0.53$ & — \\
\bottomrule
\end{tabularx}
\end{table}
\begin{equation}\label{eq:main}
\frac{1}{x^{2}} \Rightarrow x \geq 0
\end{equation}
\begin{thebibliography}{99}
\bibitem{ref1} Author, \emph{Foundations}, 2026.
\end{thebibliography}
\end{document}
"#;
    let doc = codec::text::import_tex("torture.tex".to_string(), tex.as_bytes()).expect("import_tex failed");
    let t = &doc.buffer.text;

    assert!((doc.margins_mm.0 - 22.0).abs() < 0.1, "geometry margin=2.2cm failed: {:?}", doc.margins_mm);
    for expected in [
        "Sovereign Codex Verification",
        "E. Martin",
        "ENMEI CORP",
        "Abstract",
        "Methodology",
        "Péché",
        "Grünwald",
        "naïve",
        "façade",
        "—",
        "–",
        "“quotes”",
        "[fig:1]",
        "Official Portal",
        "https://enmeicorp.pages.dev/",
        "(eq:main)",
        "Verified note.",
        "1. First item.",
        "2. Second item.",
        "Caption: Convergence trace.",
        "Metric  |  Value  |  Unit",
        "References",
        "[1] Author",
    ] {
        assert!(t.contains(expected), "missing expected token '{expected}' in:\n{t}");
    }

    for leaked in ["[htbp]", "{99}", "99", "secret_url", "\\toprule", "\\midrule", "\\bottomrule", "lcc"] {
        assert!(!t.contains(leaked), "leaked raw token '{leaked}' in:\n{t}");
    }
}

#[test]
fn latex_export_compilable_and_sidecar_roundtrip() {
    let foundry = Foundry::load();
    let doc = make_sample_doc(true);

    let mem_tex = String::from_utf8(codec::text::export_tex(&doc)).expect("utf8");
    for pat in [
        "\\usepackage{iftex}",
        "\\ifPDFTeX",
        "\\section*{Heading One}",
        "\\subsection*{Subhead Two}",
        "\\begin{enumerate}",
        "\\begin{itemize}",
        "\\textasciicircum{}",
        "\\textasciitilde{}",
        "\\frac{1}{x^{2}}",
        "\\sqrt{a^{2}+b^{2}}",
        "\\mathbb{R}",
        "\\forall",
        "\\exists",
        "\\Rightarrow",
        "\\leq",
        "% Embedded plate #1",
    ] {
        assert!(mem_tex.contains(pat), "missing '{pat}' in exported tex:\n{mem_tex}");
    }

    let dir = std::env::temp_dir().join(format!("scribe_codec_suite_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let tex_path = dir.join("sample_doc.tex");
    codec::export_to_path(&doc, DocFormat::Latex, &tex_path, &foundry).expect("export_to_path");

    let disk_tex = std::fs::read_to_string(&tex_path).expect("read disk tex");
    assert!(disk_tex.contains("\\includegraphics"), "missing includegraphics on disk export");
    let reopened = codec::open_from_path(&tex_path).expect("open_from_path tex");
    assert_eq!(reopened.plates.len(), 1, "sidecar PNG plate did not reload");
    assert_eq!((reopened.plates[0].img_w, reopened.plates[0].img_h), (8, 8));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn radiant_paper_real_world_import_if_present() {
    if let Some(raw_p) = std::env::var_os("SCRIBE_REALWORLD_TEX") {
        let p = Path::new(&raw_p);
        assert!(p.is_file(), "SCRIBE_REALWORLD_TEX file missing");
        let doc = codec::open_from_path(p).expect("open external academic tex");
        assert!(!doc.plates.is_empty(), "expected prime_radiant_v010.png plate to embed");
        assert!(!doc.buffer.text.contains("[htbp]"));
        assert!(!doc.buffer.text.contains("{99}"));
        assert!(doc.buffer.text.contains("References"));
    }
}

#[test]
fn malformed_codecs_do_not_panic() {
    for garbage in [&b""[..], &b"PK\x03\x04bad"[..], &b"%PDF-1.4\ntrunc"[..], &b"\\begin{tabular}{cc} & \\\\"[..], &b"TSCRDOC1bad"[..]] {
        let _ = codec::decode_tscr(garbage);
        let _ = codec::docx::import_docx("g".into(), garbage);
        let _ = codec::odt::import_odt("g".into(), garbage);
        let _ = codec::pdf::import_pdf("g".into(), garbage);
        let _ = codec::text::import_tex("g".into(), garbage);
    }
}

#[test]
#[ignore]
fn tectonic_compile_exported_tex() {
    let foundry = Foundry::load();
    let doc = make_sample_doc(true);

    let dir = std::env::temp_dir().join(format!("scribe_tectonic_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let tex_path = dir.join("tectonic_verify.tex");
    codec::export_to_path(&doc, DocFormat::Latex, &tex_path, &foundry).expect("export_to_path");

    let out = std::process::Command::new("tectonic")
        .arg(&tex_path)
        .current_dir(&dir)
        .output()
        .expect("failed to launch tectonic");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "tectonic compile failed:\n{stderr}");
    let pdf = dir.join("tectonic_verify.pdf");
    assert!(pdf.is_file() && std::fs::metadata(&pdf).expect("stat pdf").len() > 1024);
    let _ = std::fs::remove_dir_all(&dir);
}
//! THE SCRIBE // NODE 06: SOVEREIGN Z=100 MODALS & CITADEL INTERFACE
//! Centennial Standard 2098 | ENMEICORP Doneware Invariance

use super::desk::{DeskPalette, GuiLocale};
use super::raster::{draw_hairline_h, draw_plateau_shadow, draw_rect_border, fill_rect};
use super::richtext::GlyphCache;
use crate::nodes::vault::citadel::MemorySanctum;
use crate::nodes::vault::{CatalogRow, DocumentFormat, MAX_SECTORS, SECTOR_SIZE};
use fontdue::Font;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassphraseMode {
    SessionUnlock,
    SealActiveTab,
    DeleteEntry { doc_id: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitGuardTarget {
    CloseTab(usize),
    QuitApp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModalButtonAction {
    None,
    CloseModal,
    CatalogSelectRow(usize),
    CatalogOpenSelected,
    CatalogDeleteSelected,
    PassphraseConfirm,
    PassphraseCancel,
    GuardSave,
    GuardDiscard,
    GuardCancel,
}

pub enum ActiveModal {
    None,
    HelpCodex,
    CitadelCatalog {
        all_rows: Vec<(CatalogRow, String)>,
        rows: Vec<CatalogRow>,
        selected_idx: Option<usize>,
        filter: String,
        total_sectors: u32,
        status_msg: Option<String>,
    },
    CitadelPassphrase {
        mode: PassphraseMode,
        target_title: String,
        buf: [u8; 128],
        len: usize,
        total_sectors: u32,
        error_msg: Option<String>,
    },
    UnsavedExitGuard {
        target: ExitGuardTarget,
        dirty_tab_idx: usize,
        tab_title: String,
    },
}

impl Drop for ActiveModal {
    fn drop(&mut self) {
        self.purge_secrets();
    }
}

impl ActiveModal {
    pub fn purge_secrets(&mut self) {
        if let ActiveModal::CitadelPassphrase { buf, len, .. } = self {
            MemorySanctum::purge(buf);
            *len = 0;
        }
    }

    pub fn is_open(&self) -> bool {
        !matches!(self, ActiveModal::None)
    }

    pub fn new_citadel_catalog(
        rows: Vec<CatalogRow>,
        total_sectors: u32,
        status_msg: Option<String>,
    ) -> Self {
        let all_rows: Vec<(CatalogRow, String)> = rows
            .iter()
            .map(|r| {
                let key = format!("#{} {} {}", r.id, r.title, format_doc_fmt(r.format))
                    .to_ascii_lowercase();
                (r.clone(), key)
            })
            .collect();
        let selected_idx = if rows.is_empty() { None } else { Some(0) };
        ActiveModal::CitadelCatalog {
            all_rows,
            rows,
            selected_idx,
            filter: String::new(),
            total_sectors,
            status_msg,
        }
    }

    pub fn apply_catalog_filter(&mut self) {
        if let ActiveModal::CitadelCatalog {
            all_rows,
            rows,
            selected_idx,
            filter,
            ..
        } = self
        {
            let needle = filter.trim().to_ascii_lowercase();
            rows.clear();
            if needle.is_empty() {
                rows.extend(all_rows.iter().map(|(r, _)| r.clone()));
            } else {
                for (row, search_key) in all_rows.iter() {
                    if search_key.contains(&needle) {
                        rows.push(row.clone());
                    }
                }
            }
            *selected_idx = if rows.is_empty() { None } else { Some(0) };
        }
    }

    pub fn new_passphrase(
        mode: PassphraseMode,
        target_title: String,
        total_sectors: u32,
        error_msg: Option<String>,
    ) -> Self {
        ActiveModal::CitadelPassphrase {
            mode,
            target_title,
            buf: [0u8; 128],
            len: 0,
            total_sectors,
            error_msg,
        }
    }

    pub fn push_passphrase_char(&mut self, ch: char) {
        if let ActiveModal::CitadelPassphrase {
            buf,
            len,
            error_msg,
            ..
        } = self
        {
            if ch.is_control() {
                return;
            }
            let mut tmp = [0u8; 4];
            let encoded = ch.encode_utf8(&mut tmp).as_bytes();
            if *len + encoded.len() <= buf.len() {
                buf[*len..*len + encoded.len()].copy_from_slice(encoded);
                *len += encoded.len();
                *error_msg = None;
            }
            MemorySanctum::purge(&mut tmp);
        }
    }

    pub fn pop_passphrase_char(&mut self) {
        if let ActiveModal::CitadelPassphrase {
            buf,
            len,
            error_msg,
            ..
        } = self
        {
            if *len == 0 {
                return;
            }
            let mut new_len = *len - 1;
            while new_len > 0 && (buf[new_len] & 0xC0) == 0x80 {
                new_len -= 1;
            }
            MemorySanctum::purge(&mut buf[new_len..*len]);
            *len = new_len;
            *error_msg = None;
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn draw_modal_text(
    fb: &mut [u32],
    fb_w: usize,
    fb_h: usize,
    glyph_cache: &mut GlyphCache,
    font: &Font,
    text: &str,
    x: isize,
    baseline_y: isize,
    px_size: f32,
    color: u32,
) {
    glyph_cache.draw_ui_text(fb, fb_w, fb_h, font, text, x, baseline_y, px_size, color);
}

#[allow(clippy::too_many_arguments)]
fn draw_modal_btn(
    fb: &mut [u32],
    fb_w: usize,
    fb_h: usize,
    glyph_cache: &mut GlyphCache,
    font: &Font,
    pal: &DeskPalette,
    x: isize,
    y: isize,
    w: usize,
    h: usize,
    label: &str,
    accent: bool,
    danger: bool,
    mx: isize,
    my: isize,
) {
    let hover = mx >= x && mx < x + w as isize && my >= y && my < y + h as isize;
    let bg = if danger {
        if hover { 0x00BD4032 } else { pal.guide_delete_warn }
    } else if hover {
        pal.btn_hover
    } else {
        pal.btn_bg
    };
    let border = if danger {
        pal.guide_delete_warn
    } else if accent || hover {
        pal.gold_accent
    } else {
        pal.btn_border
    };
    let text_col = if danger {
        0x00FFFFFF
    } else if hover || accent {
        pal.btn_text_hover
    } else {
        pal.btn_text
    };

    fill_rect(fb, fb_w, fb_h, x, y, w, h, bg);
    draw_rect_border(fb, fb_w, fb_h, x, y, w, h, border);
    let text_w: f32 = label.chars().map(|c| font.metrics(c, 11.5).advance_width).sum();
    let tx = x + ((w as isize - text_w.round() as isize) / 2);
    draw_modal_text(
        fb,
        fb_w,
        fb_h,
        glyph_cache,
        font,
        label,
        tx,
        y + 19,
        11.5,
        text_col,
    );
}

fn format_bytes_human(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.2} GiB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if bytes >= 1024 * 1024 {
        format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn format_doc_fmt(fmt: DocumentFormat) -> &'static str {
    match fmt {
        DocumentFormat::Markdown => "MD",
        DocumentFormat::LaTeX => "TEX",
        DocumentFormat::Docx => "DOCX",
        DocumentFormat::Html => "LEGACY",
        DocumentFormat::Odt => "ODT",
        DocumentFormat::PlainText => "TXT",
        DocumentFormat::RichCodex => "TSCR",
        DocumentFormat::PdfReport => "PDF",
    }
}

#[allow(clippy::too_many_arguments)]
fn render_sector_telemetry_bar(
    fb: &mut [u32],
    fb_w: usize,
    fb_h: usize,
    glyph_cache: &mut GlyphCache,
    font: &Font,
    pal: &DeskPalette,
    x: isize,
    y: isize,
    w: usize,
    total_sectors: u32,
) {
    let used_bytes = total_sectors as u64 * SECTOR_SIZE as u64;
    let ratio = (total_sectors as f32 / MAX_SECTORS as f32).clamp(0.0, 1.0);
    let label = format!(
        "8 GiB Vault Telemetry: {} / {} sectors ({} / 8.00 GiB)",
        total_sectors,
        MAX_SECTORS,
        format_bytes_human(used_bytes)
    );
    draw_modal_text(
        fb,
        fb_w,
        fb_h,
        glyph_cache,
        font,
        &label,
        x,
        y,
        10.5,
        pal.status_text,
    );

    let bar_y = y + 6;
    fill_rect(fb, fb_w, fb_h, x, bar_y, w, 10, pal.scrollbar_track);
    draw_rect_border(fb, fb_w, fb_h, x, bar_y, w, 10, pal.btn_border);
    let fill_w = ((w.saturating_sub(2) as f32) * ratio).round() as usize;
    let bar_fill = if total_sectors > 0 { fill_w.max(3) } else { 0 };
    if bar_fill > 0 {
        fill_rect(fb, fb_w, fb_h, x + 1, bar_y + 1, bar_fill, 8, pal.gold_accent);
    }
}

pub fn hit_test_active_modal(
    modal: &ActiveModal,
    mx: isize,
    my: isize,
    fb_w: usize,
    fb_h: usize,
) -> ModalButtonAction {
    match modal {
        ActiveModal::None => ModalButtonAction::None,
        ActiveModal::HelpCodex => {
            const MOD_W: usize = 950;
            const MOD_H: usize = 540;
            let hx = ((fb_w.saturating_sub(MOD_W)) / 2) as isize;
            let hy = ((fb_h.saturating_sub(MOD_H)) / 2) as isize;
            let close_x = hx + MOD_W as isize - 32;
            let close_y = hy + 6;
            if (mx >= close_x && mx < close_x + 24 && my >= close_y && my < close_y + 24)
                || mx < hx
                || mx >= hx + MOD_W as isize
                || my < hy
                || my >= hy + MOD_H as isize
            {
                ModalButtonAction::CloseModal
            } else {
                ModalButtonAction::None
            }
        }
        ActiveModal::CitadelCatalog { rows, .. } => {
            const MOD_W: usize = 760;
            const MOD_H: usize = 480;
            let hx = ((fb_w.saturating_sub(MOD_W)) / 2) as isize;
            let hy = ((fb_h.saturating_sub(MOD_H)) / 2) as isize;

            let close_x = hx + MOD_W as isize - 32;
            let close_y = hy + 6;
            if mx >= close_x && mx < close_x + 24 && my >= close_y && my < close_y + 24 {
                return ModalButtonAction::CloseModal;
            }

            let list_x = hx + 24;
            let list_y = hy + 88;
            let list_w = MOD_W - 48;
            let row_h = 26isize;
            if mx >= list_x && mx < list_x + list_w as isize && my >= list_y && my < list_y + 270 {
                let idx = ((my - list_y) / row_h) as usize;
                if idx < rows.len().min(10) {
                    return ModalButtonAction::CatalogSelectRow(idx);
                }
            }

            let btn_y = hy + MOD_H as isize - 46;
            let open_x = hx + 24;
            let del_x = hx + 168;
            let cancel_x = hx + MOD_W as isize - 134;

            if mx >= open_x && mx < open_x + 130 && my >= btn_y && my < btn_y + 28 {
                return ModalButtonAction::CatalogOpenSelected;
            }
            if mx >= del_x && mx < del_x + 150 && my >= btn_y && my < btn_y + 28 {
                return ModalButtonAction::CatalogDeleteSelected;
            }
            if mx >= cancel_x && mx < cancel_x + 110 && my >= btn_y && my < btn_y + 28 {
                return ModalButtonAction::CloseModal;
            }
            ModalButtonAction::None
        }
        ActiveModal::CitadelPassphrase { .. } => {
            const MOD_W: usize = 540;
            const MOD_H: usize = 290;
            let hx = ((fb_w.saturating_sub(MOD_W)) / 2) as isize;
            let hy = ((fb_h.saturating_sub(MOD_H)) / 2) as isize;
            let btn_y = hy + MOD_H as isize - 44;
            let ok_x = hx + MOD_W as isize - 266;
            let cancel_x = hx + MOD_W as isize - 136;

            if mx >= ok_x && mx < ok_x + 122 && my >= btn_y && my < btn_y + 28 {
                ModalButtonAction::PassphraseConfirm
            } else if mx >= cancel_x && mx < cancel_x + 112 && my >= btn_y && my < btn_y + 28 {
                ModalButtonAction::PassphraseCancel
            } else {
                ModalButtonAction::None
            }
        }
        ActiveModal::UnsavedExitGuard { .. } => {
            const MOD_W: usize = 500;
            const MOD_H: usize = 200;
            let hx = ((fb_w.saturating_sub(MOD_W)) / 2) as isize;
            let hy = ((fb_h.saturating_sub(MOD_H)) / 2) as isize;
            let btn_y = hy + MOD_H as isize - 46;
            let save_x = hx + 24;
            let disc_x = hx + 160;
            let canc_x = hx + MOD_W as isize - 134;

            if mx >= save_x && mx < save_x + 120 && my >= btn_y && my < btn_y + 28 {
                ModalButtonAction::GuardSave
            } else if mx >= disc_x && mx < disc_x + 120 && my >= btn_y && my < btn_y + 28 {
                ModalButtonAction::GuardDiscard
            } else if mx >= canc_x && mx < canc_x + 110 && my >= btn_y && my < btn_y + 28 {
                ModalButtonAction::GuardCancel
            } else {
                ModalButtonAction::None
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_active_modal(
    modal: &ActiveModal,
    fb: &mut [u32],
    fb_w: usize,
    fb_h: usize,
    pal: &DeskPalette,
    glyph_cache: &mut GlyphCache,
    font: &Font,
    locale: GuiLocale,
    mx: isize,
    my: isize,
) {
    match modal {
        ActiveModal::None => {}
        ActiveModal::HelpCodex => {
            render_help_codex(fb, fb_w, fb_h, pal, glyph_cache, font, locale);
        }
        ActiveModal::CitadelCatalog {
            rows,
            selected_idx,
            filter,
            total_sectors,
            status_msg,
            ..
        } => {
            const MOD_W: usize = 760;
            const MOD_H: usize = 480;
            let hx = ((fb_w.saturating_sub(MOD_W)) / 2) as isize;
            let hy = ((fb_h.saturating_sub(MOD_H)) / 2) as isize;

            draw_plateau_shadow(fb, fb_w, fb_h, hx, hy, MOD_W, MOD_H, 20);
            fill_rect(fb, fb_w, fb_h, hx, hy, MOD_W, MOD_H, pal.paper_bg);
            draw_rect_border(fb, fb_w, fb_h, hx, hy, MOD_W, MOD_H, pal.gold_accent);

            fill_rect(fb, fb_w, fb_h, hx, hy, MOD_W, 36, pal.btn_bg);
            draw_rect_border(fb, fb_w, fb_h, hx, hy, MOD_W, 36, pal.btn_border);
            draw_modal_text(
                fb,
                fb_w,
                fb_h,
                glyph_cache,
                font,
                "CITADEL SOVEREIGN VAULT // IN-EXE INDEX",
                hx + 16,
                hy + 23,
                12.0,
                pal.btn_text_hover,
            );

            let close_x = hx + MOD_W as isize - 32;
            let close_y = hy + 6;
            fill_rect(fb, fb_w, fb_h, close_x, close_y, 24, 24, pal.guide_delete_warn);
            draw_modal_text(
                fb,
                fb_w,
                fb_h,
                glyph_cache,
                font,
                "X",
                close_x + 8,
                close_y + 17,
                12.0,
                0x00FFFFFF,
            );

            let fx = hx + 24;
            let fy = hy + 48;
            fill_rect(fb, fb_w, fb_h, fx, fy, MOD_W - 48, 28, pal.dropdown_bg);
            draw_rect_border(fb, fb_w, fb_h, fx, fy, MOD_W - 48, 28, pal.btn_border);
            let f_txt = if filter.is_empty() {
                "Type to filter titles, #id, or format...".to_string()
            } else {
                format!("Filter: {filter}_")
            };
            draw_modal_text(
                fb,
                fb_w,
                fb_h,
                glyph_cache,
                font,
                &f_txt,
                fx + 10,
                fy + 18,
                11.0,
                pal.status_text,
            );

            let list_x = hx + 24;
            let list_y = hy + 88;
            let list_w = MOD_W - 48;
            fill_rect(fb, fb_w, fb_h, list_x, list_y, list_w, 270, pal.dropdown_bg);
            draw_rect_border(fb, fb_w, fb_h, list_x, list_y, list_w, 270, pal.btn_border);

            if rows.is_empty() {
                let empty_msg = if filter.is_empty() {
                    "Vault is empty. Use Citadel -> Seal to Vault to seal an encrypted codex."
                } else {
                    "No matching codex entries in Citadel index."
                };
                draw_modal_text(
                    fb,
                    fb_w,
                    fb_h,
                    glyph_cache,
                    font,
                    empty_msg,
                    list_x + 14,
                    list_y + 30,
                    11.0,
                    pal.status_text,
                );
            } else {
                for (i, row) in rows.iter().take(10).enumerate() {
                    let ry = list_y + (i as isize * 26);
                    let is_sel = *selected_idx == Some(i);
                    if is_sel {
                        fill_rect(
                            fb,
                            fb_w,
                            fb_h,
                            list_x + 1,
                            ry + 1,
                            list_w - 2,
                            24,
                            pal.btn_active,
                        );
                        draw_rect_border(
                            fb,
                            fb_w,
                            fb_h,
                            list_x + 1,
                            ry + 1,
                            list_w - 2,
                            24,
                            pal.gold_accent,
                        );
                    }
                    let line = format!(
                        "#{}   {}   [{}]   {}   ({} sect)",
                        row.id,
                        row.title,
                        format_doc_fmt(row.format),
                        format_bytes_human(row.byte_len),
                        row.sector_count
                    );
                    let col = if is_sel {
                        pal.btn_text_hover
                    } else {
                        pal.btn_text
                    };
                    draw_modal_text(
                        fb,
                        fb_w,
                        fb_h,
                        glyph_cache,
                        font,
                        &line,
                        list_x + 10,
                        ry + 17,
                        11.0,
                        col,
                    );
                }
            }

            if let Some(msg) = status_msg {
                draw_modal_text(
                    fb,
                    fb_w,
                    fb_h,
                    glyph_cache,
                    font,
                    msg,
                    hx + 24,
                    hy + 378,
                    10.5,
                    pal.gold_accent,
                );
            }

            render_sector_telemetry_bar(
                fb,
                fb_w,
                fb_h,
                glyph_cache,
                font,
                pal,
                hx + 24,
                hy + 400,
                MOD_W - 48,
                *total_sectors,
            );

            let btn_y = hy + MOD_H as isize - 46;
            draw_modal_btn(
                fb,
                fb_w,
                fb_h,
                glyph_cache,
                font,
                pal,
                hx + 24,
                btn_y,
                130,
                28,
                "Summon Codex",
                true,
                false,
                mx,
                my,
            );
            draw_modal_btn(
                fb,
                fb_w,
                fb_h,
                glyph_cache,
                font,
                pal,
                hx + 168,
                btn_y,
                150,
                28,
                "Delete (Master Key)",
                false,
                true,
                mx,
                my,
            );
            draw_modal_btn(
                fb,
                fb_w,
                fb_h,
                glyph_cache,
                font,
                pal,
                hx + MOD_W as isize - 134,
                btn_y,
                110,
                28,
                "Close",
                false,
                false,
                mx,
                my,
            );
        }
        ActiveModal::CitadelPassphrase {
            mode,
            target_title,
            len,
            total_sectors,
            error_msg,
            ..
        } => {
            const MOD_W: usize = 540;
            const MOD_H: usize = 290;
            let hx = ((fb_w.saturating_sub(MOD_W)) / 2) as isize;
            let hy = ((fb_h.saturating_sub(MOD_H)) / 2) as isize;

            draw_plateau_shadow(fb, fb_w, fb_h, hx, hy, MOD_W, MOD_H, 20);
            fill_rect(fb, fb_w, fb_h, hx, hy, MOD_W, MOD_H, pal.paper_bg);
            draw_rect_border(fb, fb_w, fb_h, hx, hy, MOD_W, MOD_H, pal.gold_accent);

            fill_rect(fb, fb_w, fb_h, hx, hy, MOD_W, 36, pal.btn_bg);
            draw_rect_border(fb, fb_w, fb_h, hx, hy, MOD_W, 36, pal.btn_border);

            let header = match mode {
                PassphraseMode::SessionUnlock => "CITADEL // UNLOCK SESSION VAULT",
                PassphraseMode::SealActiveTab => "CITADEL // SEAL CODEX INTO EXE",
                PassphraseMode::DeleteEntry { .. } => "CITADEL // MASTER KEY DELETE CONFIRM",
            };
            draw_modal_text(
                fb,
                fb_w,
                fb_h,
                glyph_cache,
                font,
                header,
                hx + 16,
                hy + 23,
                12.0,
                pal.btn_text_hover,
            );

            let sub = format!("Target: {target_title}");
            draw_modal_text(
                fb,
                fb_w,
                fb_h,
                glyph_cache,
                font,
                &sub,
                hx + 24,
                hy + 62,
                11.5,
                pal.btn_text,
            );
            draw_modal_text(
                fb,
                fb_w,
                fb_h,
                glyph_cache,
                font,
                "Master Pass Key (Argon2id + ChaCha20-Poly1305; zero recovery):",
                hx + 24,
                hy + 86,
                10.5,
                pal.status_text,
            );

            let bx = hx + 24;
            let by = hy + 100;
            fill_rect(fb, fb_w, fb_h, bx, by, MOD_W - 48, 32, pal.dropdown_bg);
            draw_rect_border(fb, fb_w, fb_h, bx, by, MOD_W - 48, 32, pal.gold_accent);
            let stars: String = std::iter::repeat_n('*', (*len).min(48)).collect();
            let display = if *len == 0 {
                String::from("_")
            } else {
                format!("{stars}_")
            };
            draw_modal_text(
                fb,
                fb_w,
                fb_h,
                glyph_cache,
                font,
                &display,
                bx + 10,
                by + 21,
                13.0,
                pal.btn_text_hover,
            );

            if let Some(err) = error_msg {
                draw_modal_text(
                    fb,
                    fb_w,
                    fb_h,
                    glyph_cache,
                    font,
                    err,
                    hx + 24,
                    hy + 154,
                    10.5,
                    pal.guide_delete_warn,
                );
            }

            render_sector_telemetry_bar(
                fb,
                fb_w,
                fb_h,
                glyph_cache,
                font,
                pal,
                hx + 24,
                hy + 186,
                MOD_W - 48,
                *total_sectors,
            );

            let btn_y = hy + MOD_H as isize - 44;
            let is_del = matches!(mode, PassphraseMode::DeleteEntry { .. });
            let ok_label = match mode {
                PassphraseMode::SessionUnlock => "Unlock Vault",
                PassphraseMode::SealActiveTab => "Seal to EXE",
                PassphraseMode::DeleteEntry { .. } => "Delete",
            };
            let cancel_label = match mode {
                PassphraseMode::SessionUnlock => "Work Offline",
                _ => "Cancel",
            };
            draw_modal_btn(
                fb,
                fb_w,
                fb_h,
                glyph_cache,
                font,
                pal,
                hx + MOD_W as isize - 266,
                btn_y,
                122,
                28,
                ok_label,
                !is_del,
                is_del,
                mx,
                my,
            );
            draw_modal_btn(
                fb,
                fb_w,
                fb_h,
                glyph_cache,
                font,
                pal,
                hx + MOD_W as isize - 136,
                btn_y,
                112,
                28,
                cancel_label,
                false,
                false,
                mx,
                my,
            );
        }
        ActiveModal::UnsavedExitGuard { tab_title, .. } => {
            const MOD_W: usize = 500;
            const MOD_H: usize = 200;
            let hx = ((fb_w.saturating_sub(MOD_W)) / 2) as isize;
            let hy = ((fb_h.saturating_sub(MOD_H)) / 2) as isize;

            draw_plateau_shadow(fb, fb_w, fb_h, hx, hy, MOD_W, MOD_H, 20);
            fill_rect(fb, fb_w, fb_h, hx, hy, MOD_W, MOD_H, pal.paper_bg);
            draw_rect_border(fb, fb_w, fb_h, hx, hy, MOD_W, MOD_H, pal.gold_accent);

            fill_rect(fb, fb_w, fb_h, hx, hy, MOD_W, 36, pal.btn_bg);
            draw_rect_border(fb, fb_w, fb_h, hx, hy, MOD_W, 36, pal.btn_border);
            draw_modal_text(
                fb,
                fb_w,
                fb_h,
                glyph_cache,
                font,
                "UNSAVED CODEX GUARD",
                hx + 16,
                hy + 23,
                12.0,
                pal.btn_text_hover,
            );

            let msg = format!("'{tab_title}' has unsaved changes.");
            draw_modal_text(
                fb,
                fb_w,
                fb_h,
                glyph_cache,
                font,
                &msg,
                hx + 24,
                hy + 72,
                12.0,
                pal.btn_text_hover,
            );
            draw_modal_text(
                fb,
                fb_w,
                fb_h,
                glyph_cache,
                font,
                "Save before closing, discard edits, or cancel?",
                hx + 24,
                hy + 100,
                11.0,
                pal.status_text,
            );

            let btn_y = hy + MOD_H as isize - 46;
            draw_modal_btn(
                fb,
                fb_w,
                fb_h,
                glyph_cache,
                font,
                pal,
                hx + 24,
                btn_y,
                120,
                28,
                "Save",
                true,
                false,
                mx,
                my,
            );
            draw_modal_btn(
                fb,
                fb_w,
                fb_h,
                glyph_cache,
                font,
                pal,
                hx + 160,
                btn_y,
                120,
                28,
                "Discard",
                false,
                true,
                mx,
                my,
            );
            draw_modal_btn(
                fb,
                fb_w,
                fb_h,
                glyph_cache,
                font,
                pal,
                hx + MOD_W as isize - 134,
                btn_y,
                110,
                28,
                "Cancel",
                false,
                false,
                mx,
                my,
            );
        }
    }
}

fn render_help_codex(
    fb: &mut [u32],
    fb_w: usize,
    fb_h: usize,
    pal: &DeskPalette,
    glyph_cache: &mut GlyphCache,
    font: &Font,
    locale: GuiLocale,
) {
    const MOD_W: usize = 950;
    const MOD_H: usize = 540;
    let hx = ((fb_w.saturating_sub(MOD_W)) / 2) as isize;
    let hy = ((fb_h.saturating_sub(MOD_H)) / 2) as isize;

    draw_plateau_shadow(fb, fb_w, fb_h, hx, hy, MOD_W, MOD_H, 20);
    fill_rect(fb, fb_w, fb_h, hx, hy, MOD_W, MOD_H, pal.paper_bg);
    draw_rect_border(fb, fb_w, fb_h, hx, hy, MOD_W, MOD_H, pal.gold_accent);

    fill_rect(fb, fb_w, fb_h, hx, hy, MOD_W, 36, pal.btn_bg);
    draw_rect_border(fb, fb_w, fb_h, hx, hy, MOD_W, 36, pal.btn_border);

    let (title, c1_h, c1, c2_h, c2, c3_h, c3, warn_h, warn) = help_copy(locale);
    draw_modal_text(
        fb,
        fb_w,
        fb_h,
        glyph_cache,
        font,
        title,
        hx + 16,
        hy + 24,
        12.5,
        pal.btn_text_hover,
    );

    let close_x = hx + MOD_W as isize - 32;
    let close_y = hy + 6;
    fill_rect(fb, fb_w, fb_h, close_x, close_y, 24, 24, pal.guide_delete_warn);
    draw_modal_text(
        fb,
        fb_w,
        fb_h,
        glyph_cache,
        font,
        "X",
        close_x + 8,
        close_y + 17,
        12.0,
        0x00FFFFFF,
    );

    let col_w = (MOD_W - 64) / 3;
    let y0 = hy + 62;

    draw_modal_text(
        fb,
        fb_w,
        fb_h,
        glyph_cache,
        font,
        c1_h,
        hx + 22,
        y0,
        11.5,
        pal.gold_accent,
    );
    for (i, line) in c1.iter().enumerate() {
        draw_modal_text(
            fb,
            fb_w,
            fb_h,
            glyph_cache,
            font,
            line,
            hx + 22,
            y0 + 26 + (i as isize * 20),
            10.2,
            pal.btn_text,
        );
    }

    let c2_x = hx + 22 + col_w as isize;
    draw_modal_text(
        fb,
        fb_w,
        fb_h,
        glyph_cache,
        font,
        c2_h,
        c2_x,
        y0,
        11.5,
        pal.gold_accent,
    );
    for (i, line) in c2.iter().enumerate() {
        draw_modal_text(
            fb,
            fb_w,
            fb_h,
            glyph_cache,
            font,
            line,
            c2_x,
            y0 + 26 + (i as isize * 20),
            10.2,
            pal.btn_text,
        );
    }

    let c3_x = hx + 22 + (col_w * 2) as isize;
    draw_modal_text(
        fb,
        fb_w,
        fb_h,
        glyph_cache,
        font,
        c3_h,
        c3_x,
        y0,
        11.5,
        pal.gold_accent,
    );
    for (i, line) in c3.iter().enumerate() {
        draw_modal_text(
            fb,
            fb_w,
            fb_h,
            glyph_cache,
            font,
            line,
            c3_x,
            y0 + 26 + (i as isize * 20),
            10.2,
            pal.btn_text,
        );
    }

    let wy = hy + 344;
    draw_hairline_h(
        fb,
        fb_w,
        fb_h,
        hx + 22,
        hx + MOD_W as isize - 22,
        wy - 14,
        pal.desk_border,
    );
    draw_modal_text(
        fb,
        fb_w,
        fb_h,
        glyph_cache,
        font,
        warn_h,
        hx + 22,
        wy + 4,
        11.5,
        pal.guide_delete_warn,
    );
    for (i, line) in warn.iter().enumerate() {
        draw_modal_text(
            fb,
            fb_w,
            fb_h,
            glyph_cache,
            font,
            line,
            hx + 22,
            wy + 28 + (i as isize * 20),
            10.2,
            pal.btn_text,
        );
    }
}

type HelpCopy = (
    &'static str,
    &'static str,
    [&'static str; 11],
    &'static str,
    [&'static str; 11],
    &'static str,
    [&'static str; 11],
    &'static str,
    [&'static str; 6],
);

fn help_copy(locale: GuiLocale) -> HelpCopy {
    match locale {
        GuiLocale::English => (
            "THE SCRIBE // TECHNICAL MANUAL & CITADEL NOTICES (EN)",
            "[ WORKSPACE & METROLOGY ]",
            [
                "Tabs: Up to 16 codexes (+, x, Unsaved Guard)",
                "Rulers: Drag from top/left ruler -> Cyan guide",
                "Delete guide: Drag cyan guide back onto ruler",
                "Margins: Drag blue ruler clamps (3mm - 65mm)",
                "Presets: ISO 20, Bleed 3, Flyer 5, Gutter 28mm",
                "Foundry: 8 families + synthetic bold/italic",
                "Plates (+ Plate): PNG/JPEG <= 5 MiB, <= 4096px",
                "Move plate: Drag body or top cyan grip bar",
                "Resize plate: Drag any of 8 cyan handles",
                "Lists: Double Enter exits bullet/numbered list",
                "Theme / Noise: Moon icon / 48 kHz brown noise",
            ],
            "[ CODECS, MATH & HYBRID PDF/A-3b ]",
            [
                "Native .tscr: Lossless runs, plates & margins",
                "Hybrid PDF/A-3b: Archival A4 + Guard-Tail .tscr",
                "Scribe re-opens own PDFs 100% losslessly",
                "PDF open: Guard-Tail Scribe-only (foreign rejected)",
                "Office: Pure-Rust .docx & .odt (with plates)",
                "Text: Bidirectional .tex, .md, .txt",
                "LaTeX Math: \\frac{a}{b}, \\sqrt{x}, Greek",
                "Symbols: ∫ ∑ ∂ α β π ∞ routed to NewCMMath",
                "TeX export maps geometry margins + xcolor",
                "TeX import restores prose + NewCMMath math",
                "Zero DLLs, zero external runtime files",
            ],
            "[ WORKING SHORTCUTS ]",
            [
                "Ctrl+O : Open file (7 formats)",
                "Ctrl+S : Save in-place or choose target",
                "Ctrl+B / Ctrl+I : Bold / Italic toggle",
                "Ctrl+A / All : Select entire codex prose",
                "Ctrl+C / Ctrl+X / Ctrl+V : Runs & plates",
                "Ctrl+Z / Ctrl+Y : Coalescing Undo / Redo",
                "Left / Right / Home / End (+Shift) : Caret",
                "Del / Backspace : Delete prose or plate",
                "Esc : Close modal/dropdown or clear focus",
                "Mouse Wheel : Scroll multi-page A4 stack",
                "EN / FR / ES / RU : Switches UI & Help live",
            ],
            "[ CITADEL VAULT NOTICES & SECURITY WARNINGS ]",
            [
                "1. SINGLE MASTER PASS KEY: Vault unlocks once per session; all entries are ChaCha20-Poly1305 encrypted & purged on exit.",
                "2. ZERO RECOVERY: Argon2id KDF has NO backdoor. Losing your Master Pass Key permanently locks all vault sectors.",
                "3. SELF-SEALING EXE: Vault lives inside this executable (8 GiB max, RS(255,223) FEC). Keep EXE in a writable folder;",
                "   Windows locks the running image during rename-swap, so temporary .tomb cleanup finishes on next launch.",
                "4. HYBRID PDF DISCLOSURE: Exported PDF/A-3b embeds lossless .tscr inside /AF. Export .txt/.md to strip source data.",
                "5. ANTI-PROBE TRIPWIRE: Debugger attachment (PEB / TracerPid) triggers immediate Citadel termination.",
            ],
        ),
        GuiLocale::French => (
            "THE SCRIBE // MANUEL TECHNIQUE & AVERTISSEMENTS CITADEL (FR)",
            "[ ESPACE DE TRAVAIL & MÉTROLOGIE ]",
            [
                "Onglets : Jusqu'à 16 codex (+, x, Garde sortie)",
                "Règles : Glisser depuis règle -> Repère cyan",
                "Supprimer repère : Ramener sur la règle",
                "Marges : Glisser taquets bleus (3mm - 65mm)",
                "Profils : ISO 20, Fond perdu 3, Reliure 28mm",
                "Fonderie : 8 polices + gras/italique synth.",
                "Images (+ Image) : PNG/JPEG <= 5 Mo, <= 4096px",
                "Déplacer image : Glisser corps ou barre cyan",
                "Redimensionner : 8 poignées cyan périphériques",
                "Listes : Double Entrée quitte la liste",
                "Thème / Bruit : Lune / bruit brun 48 kHz",
            ],
            "[ CODECS, MATHS & PDF/A-3b HYBRIDE ]",
            [
                "Natif .tscr : Styles, marges & images sans perte",
                "PDF/A-3b Hybride : A4 archivage + .tscr queue",
                "Réouverture PDF Scribe 100% fidèle sans perte",
                "Ouverture PDF : Scribe uniquement (externes refusés)",
                "Bureautique : .docx & .odt pur Rust (+ images)",
                "Texte : .tex, .md, .txt bidirectionnels",
                "Maths LaTeX : \\frac{a}{b}, \\sqrt{x}, grecs",
                "Symboles : ∫ ∑ ∂ α β π ∞ via NewCMMath",
                "Export TeX : Marges geometry + xcolor",
                "Import TeX : Prose + formules via NewCMMath",
                "Zéro DLL, aucun fichier externe à l'exécution",
            ],
            "[ RACCOURCIS OPÉRATIONNELS ]",
            [
                "Ctrl+O : Ouvrir un document (7 formats)",
                "Ctrl+S : Enregistrer ou Exporter",
                "Ctrl+B / Ctrl+I : Basculer Gras / Italique",
                "Ctrl+A / Tout : Tout sélectionner",
                "Ctrl+C / Ctrl+X / Ctrl+V : Styles & images",
                "Ctrl+Z / Ctrl+Y : Annuler / Refaire",
                "Flèches / Début / Fin (+Shift) : Curseur",
                "Suppr / Retour : Effacer texte ou image",
                "Échap : Fermer fenêtre/menu ou désélectionner",
                "Molette : Défiler les pages A4",
                "EN / FR / ES / RU : Traduit barre & Aide",
            ],
            "[ AVERTISSEMENTS DE SÉCURITÉ CITADEL ]",
            [
                "1. CLÉ MAÎTRE UNIQUE : Déverrouillage par session en RAM verrouillée (mlock), purgé à la fermeture par X.",
                "2. AUCUNE RÉCUPÉRATION : Argon2id sans porte dérobée. L'oubli de la clé maître verrouille le coffre à jamais.",
                "3. AUTO-SCELLEMENT EXE : Coffre dans l'exécutable (8 Gio max, RS(255,223)). Placer l'EXE en dossier inscriptible ;",
                "   sous Windows le fichier .tomb temporaire est purgé au lancement suivant.",
                "4. PDF/A-3b HYBRIDE : Le PDF embarque la source .tscr (/AF). Exporter en .txt/.md pour partager sans source.",
                "5. SENTINELLE ANTI-DÉBOGAGE : Un débogueur actif (PEB / TracerPid) provoque l'arrêt immédiat du processus.",
            ],
        ),
        GuiLocale::Spanish => (
            "THE SCRIBE // MANUAL TÉCNICO Y AVISOS CITADEL (ES)",
            "[ ESPACIO DE TRABAJO Y METROLOGÍA ]",
            [
                "Pestañas: Hasta 16 códices (+, x, Guardia)",
                "Reglas: Arrastrar desde regla -> Guía cian",
                "Borrar guía: Arrastrar guía hacia la regla",
                "Márgenes: Arrastrar topes azules (3 - 65 mm)",
                "Perfiles: ISO 20, Sangrado 3, Lomo 28 mm",
                "Tipografía: 8 familias + negrita/cursiva",
                "Láminas (+ Imagen): PNG/JPEG <= 5 MB, 4096px",
                "Mover lámina: Arrastrar cuerpo o barra cian",
                "Escalar lámina: 8 tiradores cian",
                "Listas: Doble Enter sale de la lista",
                "Tema / Ruido: Luna / ruido marrón 48 kHz",
            ],
            "[ CÓDECS, MATEMÁTICAS Y PDF/A-3b HÍBRIDO ]",
            [
                "Nativo .tscr: Estilos, márgenes y láminas fieles",
                "PDF/A-3b Híbrido: Archivo A4 + cola .tscr",
                "Reabre PDFs de Scribe sin pérdida alguna",
                "Abrir PDF: Solo Scribe (externos rechazados)",
                "Ofimática: .docx y .odt en Rust puro (+ img)",
                "Texto: .tex, .md, .txt bidireccional",
                "Matemática LaTeX: \\frac{a}{b}, \\sqrt{x}, griego",
                "Símbolos: ∫ ∑ ∂ α β π ∞ con NewCMMath",
                "Exportar TeX: Márgenes geometry + xcolor",
                "Importar TeX: Prosa + fórmulas con NewCMMath",
                "Cero DLLs, cero archivos externos en runtime",
            ],
            "[ ATAJOS ACTIVOS ]",
            [
                "Ctrl+O : Abrir documento (7 formatos)",
                "Ctrl+S : Guardar o Exportar",
                "Ctrl+B / Ctrl+I : Negrita / Cursiva",
                "Ctrl+A / Todo : Seleccionar todo",
                "Ctrl+C / Ctrl+X / Ctrl+V : Texto y láminas",
                "Ctrl+Z / Ctrl+Y : Deshacer / Rehacer",
                "Izq / Der / Inicio / Fin (+Shift) : Cursor",
                "Supr / Retroceso : Borrar texto o lámina",
                "Esc : Cerrar modal/menú o limpiar selección",
                "Rueda ratón : Desplazar páginas A4",
                "EN / FR / ES / RU : Cambia interfaz y Ayuda",
            ],
            "[ AVISOS Y ADVERTENCIAS DE SEGURIDAD CITADEL ]",
            [
                "1. CLAVE MAESTRA ÚNICA: Desbloqueo por sesión en RAM fijada (mlock), purgada al cerrar con X.",
                "2. SIN RECUPERACIÓN: Argon2id sin puerta trasera. Olvidar la Clave Maestra bloquea los sectores para siempre.",
                "3. AUTOSELLADO EXE: Bóveda dentro del ejecutable (8 GiB, RS(255,223)). Use carpeta escribible;",
                "   en Windows el archivo .tomb temporal se limpia al reiniciar.",
                "4. PDF/A-3b HÍBRIDO: Incrusta .tscr en /AF. Exporte a .txt/.md si desea eliminar metadatos de origen.",
                "5. CENTINELA ANTI-DEPURACIÓN: Adjuntar un depurador (PEB / TracerPid) aborta Citadel al instante.",
            ],
        ),
        GuiLocale::Russian => (
            "THE SCRIBE // ТЕХНИЧЕСКОЕ РУКОВОДСТВО И CITADEL (RU)",
            "[ РАБОЧАЯ ОБЛАСТЬ И МЕТРОЛОГИЯ ]",
            [
                "Вкладки: до 16 кодексов (+, x, защита выхода)",
                "Линейки: тяните с линейки -> бирюзовая линия",
                "Удалить линию: перетяните обратно на линейку",
                "Поля: тяните синие фиксаторы (3мм - 65мм)",
                "Профили: ISO 20, Вылет 3, Корешок 28мм",
                "Шрифты: 8 гарнитур + синтет. жирный/курсив",
                "Вставки (+ Вставка): PNG/JPEG <= 5 МБ, 4096px",
                "Сдвиг вставки: за область или верхнюю панель",
                "Масштаб вставки: 8 бирюзовых маркеров",
                "Списки: двойной Enter выходит из списка",
                "Тема / Шум: Луна / коричневый шум 48 кГц",
            ],
            "[ КОДЕКИ, МАТЕМАТИКА И ГИБРИДНЫЙ PDF/A-3b ]",
            [
                "Нативный .tscr: без потерь стили и вставки",
                "Гибридный PDF/A-3b: архивный A4 + хвост .tscr",
                "Повторное открытие своих PDF 100% без потерь",
                "Открытие PDF: только Scribe (чужие отклоняются)",
                "Офис: чистый Rust .docx и .odt (+ вставки)",
                "Текст: двусторонние .tex, .md, .txt",
                "LaTeX: \\frac{a}{b}, \\sqrt{x}, греческие",
                "Символы: ∫ ∑ ∂ α β π ∞ через NewCMMath",
                "Экспорт TeX: поля geometry + цвет xcolor",
                "Импорт TeX: проза + формулы в NewCMMath",
                "Ноль DLL, ноль внешних файлов во время работы",
            ],
            "[ РАБОЧИЕ ГОРЯЧИЕ КЛАВИШИ ]",
            [
                "Ctrl+O : Открыть файл (7 форматов)",
                "Ctrl+S : Сохранить или Экспортировать",
                "Ctrl+B / Ctrl+I : Жирный / Курсив",
                "Ctrl+A / Всё : Выделить весь текст",
                "Ctrl+C / Ctrl+X / Ctrl+V : Фрагменты и фото",
                "Ctrl+Z / Ctrl+Y : Отмена / Повтор",
                "Стрелки / Home / End (+Shift) : Курсор",
                "Del / Backspace : Удалить текст или вставку",
                "Esc : Закрыть окно/меню или снять выделение",
                "Колесо мыши : Прокрутка страниц A4",
                "EN / FR / ES / RU : Переключает UI и Справку",
            ],
            "[ ПРЕДУПРЕЖДЕНИЯ БЕЗОПАСНОСТИ CITADEL ]",
            [
                "1. ЕДИНЫЙ МАСТЕР-ПАРОЛЬ: Разблокировка на сессию в mlock-памяти; стирается при закрытии по X.",
                "2. НЕТ ВОССТАНОВЛЕНИЯ: Argon2id без лазеек. Потеря мастер-пароля навсегда блокирует секторы.",
                "3. САМОЗАПЕЧАТЫВАНИЕ EXE: Хранилище внутри EXE (до 8 ГиБ, RS(255,223)). Запускайте из папки с записью;",
                "   в Windows временный .tomb удаляется при следующем запуске.",
                "4. ГИБРИДНЫЙ PDF: PDF/A-3b содержит исходный .tscr в /AF. Для очистки используйте экспорт в .txt/.md.",
                "5. АНТИ-ОТЛАДКА: Подключение отладчика (PEB / TracerPid) вызывает немедленный аварийный стоп.",
            ],
        ),
    }
}
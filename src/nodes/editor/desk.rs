//! THE SCRIBE // NODE 06: UNIFIED METROLOGICAL DESK & SPATIAL FACADE
//! Centennial Standard 2098 | ENMEICORP Doneware Invariance
//!
//! Autonomous Sovereign A4 Spatial Subsystem:
//! - Single-Source Pre-Baked `CommandSlot` Array (Zero Hitbox/Visual Drift Across Locales).
//! - Dirty-Flagged Ribbon Baking & Contiguous-Arena `GlyphCache` UI Text (Zero Steady-State Allocs).
//! - Stack-Formatted Rulers, Telemetry Bar & Size Badge (Zero Per-Frame Heap Allocations).
//! - Dedicated `Citadel v` Sovereign Vault Menu + `All` Selection Button.
//! - Fitts's Law 4px Release Slop & 28px Style Toggles (`[B]`, `[I]`).
//! - Slot-Anchored Dropdown Rects (Exact Alignment in EN / FR / ES / RU).
//! - Persistent Millimetric Margin State (Preserves Custom Ruler Drags Across Resizes).

use super::raster::{
    draw_dotted_h, draw_dotted_v, draw_hairline_h, draw_hairline_v, draw_plateau_shadow,
    draw_rect_border, fill_rect, set_pixel,
};
use super::richtext::{GlyphCache, ListKind};
use super::session::{MARGIN_OFFSET_BLEED_MM, MarginProfile, WorkspaceSession};
use fontdue::Font;
use std::fmt::Write as _;

pub const A4_WIDTH_MM: f32 = 210.0;
pub const A4_HEIGHT_MM: f32 = 297.0;
pub const PAGE_GAP_MM: f32 = 20.0;
pub const RULER_BREADTH_DEFAULT: usize = 22;
pub const RULER_OFFSET_MM_DEFAULT: f32 = 10.0;
pub const SNAP_TOLERANCE_PX: f32 = 11.0;
pub const MARGIN_SNAP_TOLERANCE_MM: f32 = 3.5;
pub const GUIDE_HOVER_TOLERANCE_PX: f32 = 4.0;
pub const MAX_DOCUMENT_TABS: usize = 16;

// Fixed plateau geometry to eliminate multilingual reflow jitter
pub const DESK_FIXED_WIDTH: usize = 1460;
pub const RIBBON_FIXED_WIDTH: usize = 1428;

pub const COMMAND_SLOT_COUNT: usize = 25;
pub const SEPARATOR_COUNT: usize = 10;
pub const RELEASE_SLOP_PX: isize = 4;

const RULER_10_LABELS: [&str; 30] = [
    "0", "10", "20", "30", "40", "50", "60", "70", "80", "90", "100", "110", "120", "130", "140",
    "150", "160", "170", "180", "190", "200", "210", "220", "230", "240", "250", "260", "270",
    "280", "290",
];

struct StackBuf<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> StackBuf<N> {
    #[inline(always)]
    fn new() -> Self {
        Self {
            buf: [0u8; N],
            len: 0,
        }
    }

    #[inline(always)]
    fn as_str(&self) -> &str {
        std::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }
}

impl<const N: usize> std::fmt::Write for StackBuf<N> {
    #[inline]
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let bytes = s.as_bytes();
        let avail = N.saturating_sub(self.len);
        let mut end = bytes.len().min(avail);
        while end > 0 && !s.is_char_boundary(end) {
            end -= 1;
        }
        self.buf[self.len..self.len + end].copy_from_slice(&bytes[..end]);
        self.len += end;
        Ok(())
    }
}

pub const INKS_DAY: [u32; 8] = [
    0x001A1A1A, 0x00595959, 0x00C00000, 0x00D9531E, 0x00B25900, 0x001E7E34, 0x000056B3, 0x006F42C1,
];

pub const INKS_NIGHT: [u32; 8] = [
    0x00D4D4D4, 0x00808080, 0x00F44747, 0x00CE9178, 0x00DCDCAA, 0x00B5CEA8, 0x009CDCFE, 0x00C586C0,
];

pub const FOUNDRY_NAMES: [&str; 8] = [
    "Spectral",
    "Vollkorn",
    "EB Garamond",
    "Cardo",
    "Courier Prime",
    "JetBrains Mono",
    "NewCM Math",
    "Inter UI",
];

const FOUNDRY_BTN_LABELS: [&str; 8] = [
    "Spectral v",
    "Vollkorn v",
    "EB Garamond v",
    "Cardo v",
    "Courier Prime v",
    "JetBrains Mono v",
    "NewCM Math v",
    "Inter UI v",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuiLocale {
    English,
    French,
    Spanish,
    Russian,
}

impl GuiLocale {
    pub fn cycle(self) -> Self {
        match self {
            GuiLocale::English => GuiLocale::French,
            GuiLocale::French => GuiLocale::Spanish,
            GuiLocale::Spanish => GuiLocale::Russian,
            GuiLocale::Russian => GuiLocale::English,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            GuiLocale::English => "EN",
            GuiLocale::French => "FR",
            GuiLocale::Spanish => "ES",
            GuiLocale::Russian => "RU",
        }
    }

    pub fn open_btn(self) -> &'static str {
        match self {
            GuiLocale::English => "Open",
            GuiLocale::French => "Ouvrir",
            GuiLocale::Spanish => "Abrir",
            GuiLocale::Russian => "Открыть",
        }
    }

    pub fn export_btn(self) -> &'static str {
        match self {
            GuiLocale::English => "Export v",
            GuiLocale::French => "Exporter v",
            GuiLocale::Spanish => "Exportar v",
            GuiLocale::Russian => "Экспорт v",
        }
    }

    pub fn citadel_btn(self) -> &'static str {
        "Citadel v"
    }

    pub fn undo_btn(self) -> &'static str {
        match self {
            GuiLocale::English => "Undo",
            GuiLocale::French => "Annuler",
            GuiLocale::Spanish => "Deshacer",
            GuiLocale::Russian => "Отмена",
        }
    }

    pub fn redo_btn(self) -> &'static str {
        match self {
            GuiLocale::English => "Redo",
            GuiLocale::French => "Refaire",
            GuiLocale::Spanish => "Rehacer",
            GuiLocale::Russian => "Повтор",
        }
    }

    pub fn select_all_btn(self) -> &'static str {
        match self {
            GuiLocale::English => "All",
            GuiLocale::French => "Tout",
            GuiLocale::Spanish => "Todo",
            GuiLocale::Russian => "Всё",
        }
    }

    pub fn plate_btn(self) -> &'static str {
        match self {
            GuiLocale::English => "+ Plate",
            GuiLocale::French => "+ Image",
            GuiLocale::Spanish => "+ Imagen",
            GuiLocale::Russian => "+ Вставка",
        }
    }

    pub fn math_btn(self) -> &'static str {
        match self {
            GuiLocale::English => "Math v",
            GuiLocale::French => "Maths v",
            GuiLocale::Spanish => "Matem v",
            GuiLocale::Russian => "Матем v",
        }
    }

    pub fn list_btn(self) -> &'static str {
        match self {
            GuiLocale::English => "List v",
            GuiLocale::French => "Liste v",
            GuiLocale::Spanish => "Lista v",
            GuiLocale::Russian => "Список v",
        }
    }

    pub fn ink_btn(self) -> &'static str {
        match self {
            GuiLocale::English => "Ink v",
            GuiLocale::French => "Encre v",
            GuiLocale::Spanish => "Tinta v",
            GuiLocale::Russian => "Тушь v",
        }
    }

    pub fn margins_btn(self) -> &'static str {
        match self {
            GuiLocale::English => "Margins v",
            GuiLocale::French => "Marges v",
            GuiLocale::Spanish => "Márgenes v",
            GuiLocale::Russian => "Поля v",
        }
    }

    pub fn snap_btn(self) -> &'static str {
        match self {
            GuiLocale::English => "Snap",
            GuiLocale::French => "Magnét",
            GuiLocale::Spanish => "Imán",
            GuiLocale::Russian => "Сетка",
        }
    }

    pub fn help_btn(self) -> &'static str {
        match self {
            GuiLocale::English => "? Help",
            GuiLocale::French => "? Aide",
            GuiLocale::Spanish => "? Ayuda",
            GuiLocale::Russian => "? Инфо",
        }
    }

    pub fn words_label(self) -> &'static str {
        match self {
            GuiLocale::English => "Words",
            GuiLocale::French => "Mots",
            GuiLocale::Spanish => "Palabras",
            GuiLocale::Russian => "Слов",
        }
    }

    pub fn chars_label(self) -> &'static str {
        match self {
            GuiLocale::English => "Chars",
            GuiLocale::French => "Caractères",
            GuiLocale::Spanish => "Caracteres",
            GuiLocale::Russian => "Знаков",
        }
    }

    pub fn pages_label(self) -> &'static str {
        match self {
            GuiLocale::English => "Pages",
            GuiLocale::French => "Pages",
            GuiLocale::Spanish => "Páginas",
            GuiLocale::Russian => "Страниц",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Debug, Clone, Copy)]
pub struct PaperGeometry {
    pub x: isize,
    pub y: isize,
    pub w: usize,
    pub h: usize,
    pub margin_left: usize,
    pub margin_right: usize,
    pub margin_top: usize,
    pub margin_bottom: usize,
}

impl PaperGeometry {
    #[inline(always)]
    pub fn px_per_mm(&self) -> f32 {
        self.w as f32 / A4_WIDTH_MM
    }
    #[inline(always)]
    pub fn ruler_offset_px(&self, offset_mm: f32) -> isize {
        (offset_mm * self.px_per_mm()).round() as isize
    }
    #[inline(always)]
    pub fn page_gap_px(&self) -> usize {
        (PAGE_GAP_MM * self.px_per_mm()).round() as usize
    }
    #[inline(always)]
    pub fn mm_to_px(&self, mm: f32) -> usize {
        (mm * self.px_per_mm()).round() as usize
    }
    #[inline(always)]
    pub fn px_to_mm(&self, px: usize) -> f32 {
        px as f32 / self.px_per_mm()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveDropdown {
    None,
    Export,
    Citadel,
    FontChoice,
    Inkwell,
    MathSymbols,
    MarginChoice,
    ListChoice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportTarget {
    PdfA2b,
    Docx,
    Odt,
    Latex,
    Markdown,
    Txt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CitadelTarget {
    OpenVault,
    SealToVault,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MathSymbol {
    Fraction,
    SquareRoot,
    Integral,
    Summation,
    PartialDiff,
    Alpha,
    Beta,
    Pi,
    Infinity,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CyanGuide {
    pub id: u64,
    pub is_vertical: bool,
    pub pos: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DragTarget {
    None,
    PullingNewHorizontal {
        current_y: f32,
        in_disposal_zone: bool,
    },
    PullingNewVertical {
        current_x: f32,
        in_disposal_zone: bool,
    },
    DraggingExistingGuide {
        guide_id: u64,
        current_pos: f32,
        in_disposal_zone: bool,
    },
    DraggingMarginLeft {
        start_x: isize,
    },
    DraggingMarginRight {
        start_x: isize,
    },
    DraggingMarginTop {
        start_y: isize,
    },
    DraggingMarginBottom {
        start_y: isize,
    },
    DraggingScrollbar {
        initial_mouse_y: isize,
        initial_scroll_y: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CommandAction {
    None,
    OpenFile,
    ToggleExportMenu,
    SelectExport(ExportTarget),
    ToggleCitadelMenu,
    SelectCitadel(CitadelTarget),
    Undo,
    Redo,
    ToggleFontMenu,
    SelectFont(usize),
    ToggleInkwellMenu,
    SelectInk(u32),
    ToggleMathMenu,
    InsertMath(MathSymbol),
    ToggleListMenu,
    SelectListKind(ListKind),
    ToggleMarginMenu,
    SelectMarginProfile(MarginProfile),
    InsertImagePlate,
    ToggleHelpGuide,
    CycleLocale,
    DecreaseFontSize,
    IncreaseFontSize,
    ToggleBold,
    ToggleItalic,
    SetAlignment(TextAlign),
    SelectAll,
    ToggleSnap,
    ToggleTheme,
    ToggleNoise,
    SelectTab(usize),
    CloseTab(usize),
    NewTab,
    Scroll(f32),
    DismissDropdown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotKind {
    TextButton,
    InkButton,
    ThemeIcon,
    NoiseIcon,
}

#[derive(Debug, Clone, Copy)]
pub struct CommandHitbox {
    pub x: isize,
    pub y: isize,
    pub w: usize,
    pub h: usize,
    pub action: CommandAction,
    pub kind: SlotKind,
}

impl CommandHitbox {
    pub const fn empty() -> Self {
        Self {
            x: 0,
            y: 0,
            w: 0,
            h: 0,
            action: CommandAction::None,
            kind: SlotKind::TextButton,
        }
    }

    #[inline(always)]
    pub fn contains(&self, mx: isize, my: isize, slop: isize) -> bool {
        self.w > 0
            && self.h > 0
            && mx >= (self.x - slop)
            && mx < (self.x + self.w as isize + slop)
            && my >= (self.y - slop)
            && my < (self.y + self.h as isize + slop)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DeskPalette {
    pub desk_bg: u32,
    pub desk_border: u32,
    pub paper_bg: u32,
    pub paper_border: u32,
    pub margin_dots: u32,
    pub ruler_bg: u32,
    pub ruler_border: u32,
    pub tick_major: u32,
    pub tick_medium: u32,
    pub tick_minor: u32,
    pub ruler_text: u32,
    pub vernier_clamp: u32,
    pub indicator_hairline: u32,
    pub guide_cyan: u32,
    pub guide_hover: u32,
    pub guide_delete_warn: u32,
    pub btn_bg: u32,
    pub btn_hover: u32,
    pub btn_active: u32,
    pub btn_disabled: u32,
    pub btn_border: u32,
    pub btn_text: u32,
    pub btn_text_hover: u32,
    pub btn_text_disabled: u32,
    pub gold_accent: u32,
    pub cobalt_accent: u32,
    pub status_text: u32,
    pub separator: u32,
    pub tab_bg_inactive: u32,
    pub tab_bg_active: u32,
    pub tab_border: u32,
    pub scrollbar_track: u32,
    pub scrollbar_thumb: u32,
    pub scrollbar_thumb_hover: u32,
    pub dropdown_bg: u32,
    pub dropdown_border: u32,
}

impl DeskPalette {
    pub const fn light() -> Self {
        Self {
            desk_bg: 0x00EAE4D8,
            desk_border: 0x00C4BDAF,
            paper_bg: 0x00F6F3EB,
            paper_border: 0x00D0C9B8,
            margin_dots: 0x00D0C9B8,
            ruler_bg: 0x00E5DFC8,
            ruler_border: 0x00C4BDAF,
            tick_major: 0x006B6557,
            tick_medium: 0x008A8374,
            tick_minor: 0x00B0A99A,
            ruler_text: 0x00575145,
            vernier_clamp: 0x000056B3,
            indicator_hairline: 0x0000E5FF,
            guide_cyan: 0x0000E5FF,
            guide_hover: 0x0080F2FF,
            guide_delete_warn: 0x00A3382C,
            btn_bg: 0x00DFD8CB,
            btn_hover: 0x00D3CBC0,
            btn_active: 0x00C5BCB0,
            btn_disabled: 0x00E4DFD3,
            btn_border: 0x00B8B0A2,
            btn_text: 0x002B2824,
            btn_text_hover: 0x00161412,
            btn_text_disabled: 0x009E978B,
            gold_accent: 0x00C5A059,
            cobalt_accent: 0x000056B3,
            status_text: 0x00686358,
            separator: 0x00B8B0A2,
            tab_bg_inactive: 0x00D8D0C0,
            tab_bg_active: 0x00F6F3EB,
            tab_border: 0x00B8B0A2,
            scrollbar_track: 0x00DCD4C4,
            scrollbar_thumb: 0x00B8B0A2,
            scrollbar_thumb_hover: 0x00C5A059,
            dropdown_bg: 0x00FAF8F4,
            dropdown_border: 0x009E9484,
        }
    }

    pub const fn dark() -> Self {
        Self {
            desk_bg: 0x00181818,
            desk_border: 0x003C3C3C,
            paper_bg: 0x001E1E1E,
            paper_border: 0x002B2B2B,
            margin_dots: 0x003C3C3C,
            ruler_bg: 0x0015171B,
            ruler_border: 0x002A2D35,
            tick_major: 0x008E94A3,
            tick_medium: 0x00616775,
            tick_minor: 0x003E424C,
            ruler_text: 0x00A0A7B8,
            vernier_clamp: 0x004DC4FF,
            indicator_hairline: 0x0000E5FF,
            guide_cyan: 0x0000E5FF,
            guide_hover: 0x0080F2FF,
            guide_delete_warn: 0x00D94E3D,
            btn_bg: 0x00252526,
            btn_hover: 0x002D2D2D,
            btn_active: 0x0037373D,
            btn_disabled: 0x001C1C1D,
            btn_border: 0x003C3C3C,
            btn_text: 0x00CCCCCC,
            btn_text_hover: 0x00FFFFFF,
            btn_text_disabled: 0x00555555,
            gold_accent: 0x00DCDCAA,
            cobalt_accent: 0x004DC4FF,
            status_text: 0x00858585,
            separator: 0x003C3C3C,
            tab_bg_inactive: 0x00141414,
            tab_bg_active: 0x001E1E1E,
            tab_border: 0x003C3C3C,
            scrollbar_track: 0x00141414,
            scrollbar_thumb: 0x003C3C3C,
            scrollbar_thumb_hover: 0x00DCDCAA,
            dropdown_bg: 0x00202227,
            dropdown_border: 0x00454954,
        }
    }
}

pub type PlateauPalette = DeskPalette;
pub type RulerPalette = DeskPalette;

pub struct DeskEngine {
    pub desk_x: isize,
    pub desk_y: isize,
    pub desk_w: usize,
    pub desk_h: usize,

    pub paper: PaperGeometry,
    pub locale: GuiLocale,
    pub active_ink: u32,
    pub is_bold_active: bool,
    pub is_italic_active: bool,
    pub active_alignment: TextAlign,
    pub active_font_idx: usize,
    pub font_size_pt: u32,
    pub active_margin_profile: MarginProfile,

    pub margin_left_mm: f32,
    pub margin_right_mm: f32,
    pub margin_top_mm: f32,
    pub margin_bottom_mm: f32,

    pub ruler_breadth: usize,
    pub ruler_offset_mm: f32,
    pub guides: Vec<CyanGuide>,
    pub next_guide_id: u64,
    pub drag_target: DragTarget,
    pub hovered_guide: Option<u64>,
    pub snap_enabled: bool,

    pub scroll_y: f32,
    pub total_pages: usize,

    pub active_dropdown: ActiveDropdown,
    pub hovered_cmd: CommandAction,
    pub pressed_cmd: CommandAction,

    pub command_slots: [CommandHitbox; COMMAND_SLOT_COUNT],
    pub separator_xs: [isize; SEPARATOR_COUNT],
    pub font_size_label_x: isize,
    pub font_size_label_w: usize,
    ribbon_dirty_key: (usize, usize, GuiLocale, usize),

    pub can_undo: bool,
    pub can_redo: bool,

    pub show_help_modal: bool,
}

pub type PlateauDesk = DeskEngine;

impl Default for DeskEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DeskEngine {
    pub fn new() -> Self {
        let (ml_mm, mr_mm, mt_mm, mb_mm) = MarginProfile::IsoWriting.default_mm();

        let approx_px_per_mm = 560.0 / A4_WIDTH_MM;
        let ml = (ml_mm * approx_px_per_mm).round() as usize;
        let mr = (mr_mm * approx_px_per_mm).round() as usize;
        let mt = (mt_mm * approx_px_per_mm).round() as usize;
        let mb = (mb_mm * approx_px_per_mm).round() as usize;

        Self {
            desk_x: 0,
            desk_y: 0,
            desk_w: DESK_FIXED_WIDTH,
            desk_h: 700,
            paper: PaperGeometry {
                x: 0,
                y: 0,
                w: 560,
                h: 792,
                margin_left: ml,
                margin_right: mr,
                margin_top: mt,
                margin_bottom: mb,
            },
            locale: GuiLocale::English,
            active_ink: INKS_DAY[0],
            is_bold_active: false,
            is_italic_active: false,
            active_alignment: TextAlign::Left,
            active_font_idx: 0,
            font_size_pt: 16,
            active_margin_profile: MarginProfile::IsoWriting,

            margin_left_mm: ml_mm,
            margin_right_mm: mr_mm,
            margin_top_mm: mt_mm,
            margin_bottom_mm: mb_mm,

            ruler_breadth: RULER_BREADTH_DEFAULT,
            ruler_offset_mm: RULER_OFFSET_MM_DEFAULT,
            guides: Vec::new(),
            next_guide_id: 1,
            drag_target: DragTarget::None,
            hovered_guide: None,
            snap_enabled: true,

            scroll_y: 0.0,
            total_pages: 1,

            active_dropdown: ActiveDropdown::None,
            hovered_cmd: CommandAction::None,
            pressed_cmd: CommandAction::None,

            command_slots: [CommandHitbox::empty(); COMMAND_SLOT_COUNT],
            separator_xs: [0; SEPARATOR_COUNT],
            font_size_label_x: 0,
            font_size_label_w: 32,
            ribbon_dirty_key: (0, 0, GuiLocale::English, usize::MAX),

            can_undo: false,
            can_redo: false,
            show_help_modal: false,
        }
    }

    pub fn apply_margins_from_mm(&mut self) {
        let mm_px = self.paper.px_per_mm();
        let min_m = (MARGIN_OFFSET_BLEED_MM * mm_px).round() as usize;
        let max_m = (65.0 * mm_px).round() as usize;

        self.paper.margin_left = (self.margin_left_mm * mm_px).round().max(0.0) as usize;
        self.paper.margin_right = (self.margin_right_mm * mm_px).round().max(0.0) as usize;
        self.paper.margin_top = (self.margin_top_mm * mm_px).round().max(0.0) as usize;
        self.paper.margin_bottom = (self.margin_bottom_mm * mm_px).round().max(0.0) as usize;

        self.paper.margin_left = self.paper.margin_left.clamp(min_m, max_m);
        self.paper.margin_right = self.paper.margin_right.clamp(min_m, max_m);
        self.paper.margin_top = self.paper.margin_top.clamp(min_m, max_m);
        self.paper.margin_bottom = self.paper.margin_bottom.clamp(min_m, max_m);
    }

    pub fn update_geometry(&mut self, fb_w: usize, fb_h: usize, font_ui: &Font) {
        if fb_w < 200 || fb_h < 200 {
            return;
        }
        let key = (fb_w, fb_h, self.locale, self.active_font_idx);
        if key == self.ribbon_dirty_key {
            return;
        }

        let avail_h = fb_h.saturating_sub(190);
        let avail_w = fb_w.saturating_sub(220);

        let mut target_h = (avail_h as f32 * 0.90).round() as usize;
        let mut target_w = ((target_h as f32) / std::f32::consts::SQRT_2).round() as usize;

        if target_w > avail_w {
            target_w = (avail_w as f32 * 0.90).round() as usize;
            target_h = ((target_w as f32) * std::f32::consts::SQRT_2).round() as usize;
        }

        self.paper.w = target_w.clamp(320, 1100);
        self.paper.h = target_h.clamp(452, 1555);

        self.apply_margins_from_mm();

        let mm_px = self.paper.px_per_mm();
        let ruler_offset_px = (RULER_OFFSET_MM_DEFAULT * mm_px).round() as usize;
        let pad_top = 70 + self.ruler_breadth + ruler_offset_px;
        let pad_bottom = 52;

        self.desk_w = DESK_FIXED_WIDTH.min(fb_w.saturating_sub(16));
        self.desk_h = self.paper.h + pad_top + pad_bottom;

        self.desk_x = ((fb_w.saturating_sub(self.desk_w)) / 2) as isize;
        self.desk_y = ((fb_h.saturating_sub(self.desk_h)) / 2) as isize;

        self.paper.x = self.desk_x + ((self.desk_w.saturating_sub(self.paper.w)) / 2) as isize;
        self.paper.y = self.desk_y + pad_top as isize;

        self.bake_command_ribbon(font_ui);
        self.ribbon_dirty_key = key;
    }

    pub fn bake_command_ribbon(&mut self, font_ui: &Font) {
        struct RibbonBuilder<'a> {
            slots: &'a mut [CommandHitbox; COMMAND_SLOT_COUNT],
            seps: &'a mut [isize; SEPARATOR_COUNT],
            slot_idx: usize,
            sep_idx: usize,
            pen_x: isize,
            by: isize,
            bh: usize,
        }

        impl<'a> RibbonBuilder<'a> {
            fn push_slot(&mut self, w: usize, action: CommandAction, kind: SlotKind) {
                if self.slot_idx < COMMAND_SLOT_COUNT {
                    self.slots[self.slot_idx] = CommandHitbox {
                        x: self.pen_x,
                        y: self.by,
                        w,
                        h: self.bh,
                        action,
                        kind,
                    };
                    self.slot_idx += 1;
                }
                self.pen_x += w as isize + 4;
            }

            fn push_sep(&mut self) {
                if self.sep_idx < SEPARATOR_COUNT {
                    self.seps[self.sep_idx] = self.pen_x;
                    self.sep_idx += 1;
                }
                self.pen_x += 5;
            }

            fn push_spacer(&mut self, w: usize) -> isize {
                let x = self.pen_x;
                self.pen_x += w as isize + 4;
                x
            }
        }

        let (tb_x, tb_y, _, _) = self.command_bar_rect();
        let loc = self.locale;
        let font_label = FOUNDRY_BTN_LABELS[self.active_font_idx.min(FOUNDRY_BTN_LABELS.len() - 1)];

        let measure = |label: &str, min_w: usize, extra_pad: usize| -> usize {
            let text_w = calculate_text_width(font_ui, label, 11.0).ceil() as usize;
            (text_w + extra_pad).max(min_w)
        };

        let mut b = RibbonBuilder {
            slots: &mut self.command_slots,
            seps: &mut self.separator_xs,
            slot_idx: 0,
            sep_idx: 0,
            pen_x: tb_x + 6,
            by: tb_y + 3,
            bh: 24,
        };

        // Group 1: File, Export & Citadel Vault
        b.push_slot(
            measure(loc.open_btn(), 42, 14),
            CommandAction::OpenFile,
            SlotKind::TextButton,
        );
        b.push_slot(
            measure(loc.export_btn(), 60, 14),
            CommandAction::ToggleExportMenu,
            SlotKind::TextButton,
        );
        b.push_slot(
            measure(loc.citadel_btn(), 62, 14),
            CommandAction::ToggleCitadelMenu,
            SlotKind::TextButton,
        );
        b.push_sep();

        // Group 2: Undo / Redo
        b.push_slot(
            measure(loc.undo_btn(), 40, 12),
            CommandAction::Undo,
            SlotKind::TextButton,
        );
        b.push_slot(
            measure(loc.redo_btn(), 40, 12),
            CommandAction::Redo,
            SlotKind::TextButton,
        );
        b.push_sep();

        // Group 3: Foundry, Size, Style
        b.push_slot(
            measure(font_label, 84, 14),
            CommandAction::ToggleFontMenu,
            SlotKind::TextButton,
        );
        b.push_slot(
            measure("A-", 24, 10),
            CommandAction::DecreaseFontSize,
            SlotKind::TextButton,
        );

        let size_label_x = b.push_spacer(30);

        b.push_slot(
            measure("A+", 24, 10),
            CommandAction::IncreaseFontSize,
            SlotKind::TextButton,
        );
        b.push_slot(
            measure("B", 26, 12),
            CommandAction::ToggleBold,
            SlotKind::TextButton,
        );
        b.push_slot(
            measure("I", 26, 12),
            CommandAction::ToggleItalic,
            SlotKind::TextButton,
        );
        b.push_sep();

        // Group 4: Alignment & Select All
        b.push_slot(
            measure("[L]", 26, 10),
            CommandAction::SetAlignment(TextAlign::Left),
            SlotKind::TextButton,
        );
        b.push_slot(
            measure("[C]", 26, 10),
            CommandAction::SetAlignment(TextAlign::Center),
            SlotKind::TextButton,
        );
        b.push_slot(
            measure("[R]", 26, 10),
            CommandAction::SetAlignment(TextAlign::Right),
            SlotKind::TextButton,
        );
        b.push_slot(
            measure("[J]", 26, 10),
            CommandAction::SetAlignment(TextAlign::Justify),
            SlotKind::TextButton,
        );
        b.push_slot(
            measure(loc.select_all_btn(), 32, 12),
            CommandAction::SelectAll,
            SlotKind::TextButton,
        );
        b.push_sep();

        // Group 5: Enluminure, Math, Lists
        b.push_slot(
            measure(loc.plate_btn(), 50, 12),
            CommandAction::InsertImagePlate,
            SlotKind::TextButton,
        );
        b.push_slot(
            measure(loc.math_btn(), 46, 12),
            CommandAction::ToggleMathMenu,
            SlotKind::TextButton,
        );
        b.push_slot(
            measure(loc.list_btn(), 46, 12),
            CommandAction::ToggleListMenu,
            SlotKind::TextButton,
        );
        b.push_sep();

        // Group 6: Inkwell
        b.push_slot(
            measure(loc.ink_btn(), 52, 24),
            CommandAction::ToggleInkwellMenu,
            SlotKind::InkButton,
        );
        b.push_sep();

        // Group 7: Margins
        b.push_slot(
            measure(loc.margins_btn(), 56, 12),
            CommandAction::ToggleMarginMenu,
            SlotKind::TextButton,
        );
        b.push_sep();

        // Group 8: Snap
        b.push_slot(
            measure(loc.snap_btn(), 42, 12),
            CommandAction::ToggleSnap,
            SlotKind::TextButton,
        );
        b.push_sep();

        // Group 9: Locale
        b.push_slot(
            measure(loc.code(), 28, 10),
            CommandAction::CycleLocale,
            SlotKind::TextButton,
        );
        b.push_sep();

        // Group 10: Help
        b.push_slot(
            measure(loc.help_btn(), 42, 12),
            CommandAction::ToggleHelpGuide,
            SlotKind::TextButton,
        );
        b.push_sep();

        // Group 11: Theme & Brown Noise
        b.push_slot(26, CommandAction::ToggleTheme, SlotKind::ThemeIcon);
        b.push_slot(26, CommandAction::ToggleNoise, SlotKind::NoiseIcon);

        self.font_size_label_x = size_label_x;
        self.font_size_label_w = 30;
    }

    fn slot_label(&self, action: CommandAction) -> &'static str {
        match action {
            CommandAction::OpenFile => self.locale.open_btn(),
            CommandAction::ToggleExportMenu => self.locale.export_btn(),
            CommandAction::ToggleCitadelMenu => self.locale.citadel_btn(),
            CommandAction::Undo => self.locale.undo_btn(),
            CommandAction::Redo => self.locale.redo_btn(),
            CommandAction::ToggleFontMenu => {
                FOUNDRY_BTN_LABELS[self.active_font_idx.min(FOUNDRY_BTN_LABELS.len() - 1)]
            }
            CommandAction::DecreaseFontSize => "A-",
            CommandAction::IncreaseFontSize => "A+",
            CommandAction::ToggleBold => "B",
            CommandAction::ToggleItalic => "I",
            CommandAction::SetAlignment(TextAlign::Left) => "[L]",
            CommandAction::SetAlignment(TextAlign::Center) => "[C]",
            CommandAction::SetAlignment(TextAlign::Right) => "[R]",
            CommandAction::SetAlignment(TextAlign::Justify) => "[J]",
            CommandAction::SelectAll => self.locale.select_all_btn(),
            CommandAction::InsertImagePlate => self.locale.plate_btn(),
            CommandAction::ToggleMathMenu => self.locale.math_btn(),
            CommandAction::ToggleListMenu => self.locale.list_btn(),
            CommandAction::ToggleInkwellMenu => self.locale.ink_btn(),
            CommandAction::ToggleMarginMenu => self.locale.margins_btn(),
            CommandAction::ToggleSnap => self.locale.snap_btn(),
            CommandAction::CycleLocale => self.locale.code(),
            CommandAction::ToggleHelpGuide => self.locale.help_btn(),
            _ => "",
        }
    }

    fn is_slot_enabled(&self, action: CommandAction) -> bool {
        match action {
            CommandAction::Undo => self.can_undo,
            CommandAction::Redo => self.can_redo,
            _ => true,
        }
    }

    fn is_slot_active(
        &self,
        action: CommandAction,
        is_dark_mode: bool,
        is_noise_active: bool,
    ) -> bool {
        match action {
            CommandAction::ToggleExportMenu => self.active_dropdown == ActiveDropdown::Export,
            CommandAction::ToggleCitadelMenu => self.active_dropdown == ActiveDropdown::Citadel,
            CommandAction::ToggleFontMenu => self.active_dropdown == ActiveDropdown::FontChoice,
            CommandAction::ToggleBold => self.is_bold_active,
            CommandAction::ToggleItalic => self.is_italic_active,
            CommandAction::SetAlignment(a) => self.active_alignment == a,
            CommandAction::ToggleMathMenu => self.active_dropdown == ActiveDropdown::MathSymbols,
            CommandAction::ToggleListMenu => self.active_dropdown == ActiveDropdown::ListChoice,
            CommandAction::ToggleInkwellMenu => self.active_dropdown == ActiveDropdown::Inkwell,
            CommandAction::ToggleMarginMenu => self.active_dropdown == ActiveDropdown::MarginChoice,
            CommandAction::ToggleSnap => self.snap_enabled,
            CommandAction::ToggleHelpGuide => self.show_help_modal,
            CommandAction::ToggleTheme => is_dark_mode,
            CommandAction::ToggleNoise => is_noise_active,
            _ => false,
        }
    }

    fn slot_x_for_action(&self, action: CommandAction) -> isize {
        for slot in &self.command_slots {
            if slot.action == action {
                return slot.x;
            }
        }
        self.command_bar_rect().0 + 6
    }

    pub fn dropdown_rect(&self, dropdown: ActiveDropdown) -> (isize, isize, usize, usize) {
        let (tb_x, tb_y, tb_w, _) = self.command_bar_rect();
        let dy = tb_y + 32;

        let (raw_x, dw, dh) = match dropdown {
            ActiveDropdown::Export => (
                self.slot_x_for_action(CommandAction::ToggleExportMenu),
                210usize,
                6 * 22 + 8,
            ),
            ActiveDropdown::Citadel => (
                self.slot_x_for_action(CommandAction::ToggleCitadelMenu),
                190usize,
                2 * 22 + 8,
            ),
            ActiveDropdown::FontChoice => (
                self.slot_x_for_action(CommandAction::ToggleFontMenu),
                140usize,
                FOUNDRY_NAMES.len() * 22 + 8,
            ),
            ActiveDropdown::MathSymbols => (
                self.slot_x_for_action(CommandAction::ToggleMathMenu),
                180usize,
                9 * 22 + 8,
            ),
            ActiveDropdown::ListChoice => (
                self.slot_x_for_action(CommandAction::ToggleListMenu),
                170usize,
                3 * 22 + 8,
            ),
            ActiveDropdown::Inkwell => (
                self.slot_x_for_action(CommandAction::ToggleInkwellMenu),
                110usize,
                60usize,
            ),
            ActiveDropdown::MarginChoice => (
                self.slot_x_for_action(CommandAction::ToggleMarginMenu),
                190usize,
                5 * 22 + 8,
            ),
            ActiveDropdown::None => return (0, 0, 0, 0),
        };

        let max_x = tb_x + tb_w as isize - dw as isize;
        let dx = raw_x.min(max_x).max(tb_x);
        (dx, dy, dw, dh)
    }

    pub fn command_bar_rect(&self) -> (isize, isize, usize, usize) {
        let w = RIBBON_FIXED_WIDTH.min(self.desk_w.saturating_sub(24));
        let x = self.desk_x + ((self.desk_w.saturating_sub(w)) / 2) as isize;
        let y = self.desk_y + 8;
        (x, y, w, 30)
    }

    pub fn tab_strip_rect(&self) -> (isize, isize, usize, usize) {
        let (cx, _, cw, _) = self.command_bar_rect();
        let y = self.desk_y + 42;
        (cx, y, cw, 24)
    }

    pub fn horizontal_ruler_rect(&self) -> (isize, isize, usize, usize) {
        let offset = self.paper.ruler_offset_px(self.ruler_offset_mm);
        let x = self.paper.x;
        let y = self.paper.y - offset - (self.ruler_breadth as isize);
        (x, y, self.paper.w, self.ruler_breadth)
    }

    pub fn vertical_ruler_rect(&self) -> (isize, isize, usize, usize) {
        let offset = self.paper.ruler_offset_px(self.ruler_offset_mm);
        let x = self.paper.x - offset - (self.ruler_breadth as isize);
        let y = self.paper.y;
        (x, y, self.ruler_breadth, self.paper.h)
    }

    pub fn scrollbar_rect(&self) -> (isize, isize, usize, usize) {
        let offset = self.paper.ruler_offset_px(self.ruler_offset_mm);
        let w = 8usize;
        let x = self.paper.x + self.paper.w as isize + offset;
        let y = self.paper.y;
        let h = self.paper.h;
        (x, y, w, h)
    }

    pub fn total_virtual_height(&self) -> f32 {
        let gap = self.paper.page_gap_px() as f32;
        let page_h = self.paper.h as f32;
        (self.total_pages as f32 * page_h) + ((self.total_pages.saturating_sub(1)) as f32 * gap)
    }

    pub fn snap_coordinate(&self, pos: f32, is_vertical: bool) -> f32 {
        if !self.snap_enabled {
            return pos;
        }
        let total_span = if is_vertical {
            self.paper.w as f32
        } else {
            self.paper.h as f32
        };
        let (m_start, m_end) = if is_vertical {
            (
                self.paper.margin_left as f32,
                (self.paper.w - self.paper.margin_right) as f32,
            )
        } else {
            (
                self.paper.margin_top as f32,
                (self.paper.h - self.paper.margin_bottom) as f32,
            )
        };
        let center = (total_span * 0.5).round();
        let snap_targets = [0.0, m_start, center, m_end, total_span];

        let mut best_target = pos;
        let mut min_diff = SNAP_TOLERANCE_PX;
        for &target in &snap_targets {
            let diff = (pos - target).abs();
            if diff <= min_diff {
                min_diff = diff;
                best_target = target;
            }
        }
        best_target
    }

    pub fn hit_test_guides(&self, mx: isize, my: isize) -> Option<u64> {
        let mut closest = None;
        let mut min_dist = GUIDE_HOVER_TOLERANCE_PX;
        for guide in &self.guides {
            let guide_screen = if guide.is_vertical {
                self.paper.x as f32 + guide.pos
            } else {
                self.paper.y as f32 + guide.pos
            };
            let dist = if guide.is_vertical {
                (mx as f32 - guide_screen).abs()
            } else {
                (my as f32 - guide_screen).abs()
            };
            if dist <= min_dist {
                min_dist = dist;
                closest = Some(guide.id);
            }
        }
        closest
    }

    pub fn hit_test_commands(
        &self,
        mx: isize,
        my: isize,
        session: &WorkspaceSession,
        fb_w: usize,
        fb_h: usize,
    ) -> CommandAction {
        if self.show_help_modal {
            const MOD_W: usize = 950;
            const MOD_H: usize = 540;
            let hx = ((fb_w.saturating_sub(MOD_W)) / 2) as isize;
            let hy = ((fb_h.saturating_sub(MOD_H)) / 2) as isize;
            let close_x = hx + MOD_W as isize - 32;
            let close_y = hy + 6;

            if mx >= close_x && mx < close_x + 24 && my >= close_y && my < close_y + 24 {
                return CommandAction::ToggleHelpGuide;
            }
            if mx < hx || mx >= hx + MOD_W as isize || my < hy || my >= hy + MOD_H as isize {
                return CommandAction::ToggleHelpGuide;
            }
            return CommandAction::None;
        }

        if self.active_dropdown != ActiveDropdown::None {
            let (dx, dy, dw, dh) = self.dropdown_rect(self.active_dropdown);
            let inside = mx >= dx && mx < dx + dw as isize && my >= dy && my < dy + dh as isize;

            match self.active_dropdown {
                ActiveDropdown::Export => {
                    if inside {
                        let idx = ((my - dy - 4) / 22).clamp(0, 5) as usize;
                        let target = match idx {
                            0 => ExportTarget::PdfA2b,
                            1 => ExportTarget::Docx,
                            2 => ExportTarget::Odt,
                            3 => ExportTarget::Latex,
                            4 => ExportTarget::Markdown,
                            _ => ExportTarget::Txt,
                        };
                        return CommandAction::SelectExport(target);
                    }
                    return CommandAction::DismissDropdown;
                }
                ActiveDropdown::Citadel => {
                    if inside {
                        let idx = ((my - dy - 4) / 22).clamp(0, 1) as usize;
                        let target = if idx == 0 {
                            CitadelTarget::OpenVault
                        } else {
                            CitadelTarget::SealToVault
                        };
                        return CommandAction::SelectCitadel(target);
                    }
                    return CommandAction::DismissDropdown;
                }
                ActiveDropdown::FontChoice => {
                    if inside {
                        let idx = ((my - dy - 4) / 22).clamp(0, FOUNDRY_NAMES.len() as isize - 1)
                            as usize;
                        return CommandAction::SelectFont(idx);
                    }
                    return CommandAction::DismissDropdown;
                }
                ActiveDropdown::MathSymbols => {
                    if inside {
                        let idx = ((my - dy - 4) / 22).clamp(0, 8) as usize;
                        let sym = match idx {
                            0 => MathSymbol::Fraction,
                            1 => MathSymbol::SquareRoot,
                            2 => MathSymbol::Integral,
                            3 => MathSymbol::Summation,
                            4 => MathSymbol::PartialDiff,
                            5 => MathSymbol::Alpha,
                            6 => MathSymbol::Beta,
                            7 => MathSymbol::Pi,
                            _ => MathSymbol::Infinity,
                        };
                        return CommandAction::InsertMath(sym);
                    }
                    return CommandAction::DismissDropdown;
                }
                ActiveDropdown::ListChoice => {
                    if inside {
                        let idx = ((my - dy - 4) / 22).clamp(0, 2) as usize;
                        let kind = match idx {
                            0 => ListKind::None,
                            1 => ListKind::Bullet,
                            _ => ListKind::Numbered(1),
                        };
                        return CommandAction::SelectListKind(kind);
                    }
                    return CommandAction::DismissDropdown;
                }
                ActiveDropdown::Inkwell => {
                    if inside {
                        for row in 0..2 {
                            for col in 0..4 {
                                let idx = row * 4 + col;
                                let cx = dx + 18 + (col as isize * 22);
                                let cy = dy + 18 + (row as isize * 22);
                                if (mx - cx) * (mx - cx) + (my - cy) * (my - cy) <= 64 {
                                    return CommandAction::SelectInk(INKS_DAY[idx]);
                                }
                            }
                        }
                    }
                    return CommandAction::DismissDropdown;
                }
                ActiveDropdown::MarginChoice => {
                    if inside {
                        let idx = ((my - dy - 4) / 22).clamp(0, 4) as usize;
                        let profile = match idx {
                            0 => MarginProfile::IsoWriting,
                            1 => MarginProfile::OffsetBleed,
                            2 => MarginProfile::FlyerSafe,
                            3 => MarginProfile::PosterDisplay,
                            _ => MarginProfile::BookGutter,
                        };
                        return CommandAction::SelectMarginProfile(profile);
                    }
                    return CommandAction::DismissDropdown;
                }
                ActiveDropdown::None => {}
            }
        }

        let (tab_strip_x, tab_strip_y, tab_strip_w, tab_strip_h) = self.tab_strip_rect();
        if mx >= tab_strip_x
            && mx < tab_strip_x + tab_strip_w as isize
            && my >= tab_strip_y
            && my < tab_strip_y + tab_strip_h as isize
        {
            let mut pen_x = tab_strip_x + 4;
            for (idx, tab) in session.tabs.iter().enumerate() {
                let disp_title = tab.tab_display_title();
                let tw = 120.min(disp_title.len() * 8 + 38);
                if mx >= pen_x && mx < pen_x + tw as isize {
                    let close_x = pen_x + tw as isize - 18;
                    if mx >= close_x && mx < close_x + 14 {
                        return CommandAction::CloseTab(idx);
                    }
                    return CommandAction::SelectTab(idx);
                }
                pen_x += tw as isize + 3;
            }

            if session.tabs.len() < MAX_DOCUMENT_TABS && mx >= pen_x && mx < pen_x + 24 {
                return CommandAction::NewTab;
            }
        }

        let (tb_x, tb_y, tb_w, tb_h) = self.command_bar_rect();
        if mx < tb_x || mx >= tb_x + tb_w as isize || my < tb_y || my >= tb_y + tb_h as isize {
            return CommandAction::None;
        }

        let ribbon_right = tb_x + tb_w as isize;
        for slot in &self.command_slots {
            if slot.x + slot.w as isize > ribbon_right {
                break;
            }
            if slot.contains(mx, my, 0) && self.is_slot_enabled(slot.action) {
                return slot.action;
            }
        }

        CommandAction::None
    }

    pub fn handle_mouse_move(
        &mut self,
        mx: isize,
        my: isize,
        session: &WorkspaceSession,
        fb_w: usize,
        fb_h: usize,
    ) -> bool {
        match self.drag_target {
            DragTarget::None => {
                let new_hover_guide = self.hit_test_guides(mx, my);
                let hit_cmd = self.hit_test_commands(mx, my, session, fb_w, fb_h);
                let mut repaint = false;
                if new_hover_guide != self.hovered_guide {
                    self.hovered_guide = new_hover_guide;
                    repaint = true;
                }
                if hit_cmd != self.hovered_cmd {
                    self.hovered_cmd = hit_cmd;
                    repaint = true;
                }
                repaint
            }
            DragTarget::PullingNewHorizontal { .. } => {
                let (_, hr_y, _, hr_h) = self.horizontal_ruler_rect();
                let raw_pos = my as f32 - self.paper.y as f32;
                let snapped = self.snap_coordinate(raw_pos, false);
                let in_disposal = my <= (hr_y + hr_h as isize);
                self.drag_target = DragTarget::PullingNewHorizontal {
                    current_y: snapped,
                    in_disposal_zone: in_disposal,
                };
                true
            }
            DragTarget::PullingNewVertical { .. } => {
                let (vr_x, _, vr_w, _) = self.vertical_ruler_rect();
                let raw_pos = mx as f32 - self.paper.x as f32;
                let snapped = self.snap_coordinate(raw_pos, true);
                let in_disposal = mx <= (vr_x + vr_w as isize);
                self.drag_target = DragTarget::PullingNewVertical {
                    current_x: snapped,
                    in_disposal_zone: in_disposal,
                };
                true
            }
            DragTarget::DraggingExistingGuide { guide_id, .. } => {
                if let Some(guide) = self.guides.iter().find(|g| g.id == guide_id) {
                    if guide.is_vertical {
                        let (vr_x, _, vr_w, _) = self.vertical_ruler_rect();
                        let raw_pos = mx as f32 - self.paper.x as f32;
                        let snapped = self.snap_coordinate(raw_pos, true);
                        self.drag_target = DragTarget::DraggingExistingGuide {
                            guide_id,
                            current_pos: snapped,
                            in_disposal_zone: mx <= (vr_x + vr_w as isize),
                        };
                    } else {
                        let (_, hr_y, _, hr_h) = self.horizontal_ruler_rect();
                        let raw_pos = my as f32 - self.paper.y as f32;
                        let snapped = self.snap_coordinate(raw_pos, false);
                        self.drag_target = DragTarget::DraggingExistingGuide {
                            guide_id,
                            current_pos: snapped,
                            in_disposal_zone: my <= (hr_y + hr_h as isize),
                        };
                    }
                    return true;
                }
                false
            }
            DragTarget::DraggingMarginLeft { .. } => {
                let min_px = self.paper.mm_to_px(MARGIN_OFFSET_BLEED_MM);
                let max_px = self
                    .paper
                    .w
                    .saturating_sub(self.paper.margin_right + 80)
                    .max(min_px);
                let raw_px = (mx - self.paper.x).max(0) as usize;
                let raw_mm = self.paper.px_to_mm(raw_px);
                let target_mm = if self.snap_enabled {
                    WorkspaceSession::snap_margin_mm(raw_mm, MARGIN_SNAP_TOLERANCE_MM)
                } else {
                    raw_mm
                };
                let target_px = self.paper.mm_to_px(target_mm);
                let clamped_px = target_px.clamp(min_px, max_px);
                self.paper.margin_left = clamped_px;
                self.margin_left_mm = if clamped_px == target_px {
                    target_mm
                } else {
                    self.paper.px_to_mm(clamped_px)
                };
                self.active_margin_profile = MarginProfile::Custom;
                true
            }
            DragTarget::DraggingMarginRight { .. } => {
                let min_px = self.paper.mm_to_px(MARGIN_OFFSET_BLEED_MM);
                let max_px = self
                    .paper
                    .w
                    .saturating_sub(self.paper.margin_left + 80)
                    .max(min_px);
                let raw_px = ((self.paper.x + self.paper.w as isize) - mx).max(0) as usize;
                let raw_mm = self.paper.px_to_mm(raw_px);
                let target_mm = if self.snap_enabled {
                    WorkspaceSession::snap_margin_mm(raw_mm, MARGIN_SNAP_TOLERANCE_MM)
                } else {
                    raw_mm
                };
                let target_px = self.paper.mm_to_px(target_mm);
                let clamped_px = target_px.clamp(min_px, max_px);
                self.paper.margin_right = clamped_px;
                self.margin_right_mm = if clamped_px == target_px {
                    target_mm
                } else {
                    self.paper.px_to_mm(clamped_px)
                };
                self.active_margin_profile = MarginProfile::Custom;
                true
            }
            DragTarget::DraggingMarginTop { .. } => {
                let min_px = self.paper.mm_to_px(MARGIN_OFFSET_BLEED_MM);
                let max_px = self
                    .paper
                    .h
                    .saturating_sub(self.paper.margin_bottom + 80)
                    .max(min_px);
                let raw_px = (my - self.paper.y).max(0) as usize;
                let raw_mm = self.paper.px_to_mm(raw_px);
                let target_mm = if self.snap_enabled {
                    WorkspaceSession::snap_margin_mm(raw_mm, MARGIN_SNAP_TOLERANCE_MM)
                } else {
                    raw_mm
                };
                let target_px = self.paper.mm_to_px(target_mm);
                let clamped_px = target_px.clamp(min_px, max_px);
                self.paper.margin_top = clamped_px;
                self.margin_top_mm = if clamped_px == target_px {
                    target_mm
                } else {
                    self.paper.px_to_mm(clamped_px)
                };
                self.active_margin_profile = MarginProfile::Custom;
                true
            }
            DragTarget::DraggingMarginBottom { .. } => {
                let min_px = self.paper.mm_to_px(MARGIN_OFFSET_BLEED_MM);
                let max_px = self
                    .paper
                    .h
                    .saturating_sub(self.paper.margin_top + 80)
                    .max(min_px);
                let raw_px = ((self.paper.y + self.paper.h as isize) - my).max(0) as usize;
                let raw_mm = self.paper.px_to_mm(raw_px);
                let target_mm = if self.snap_enabled {
                    WorkspaceSession::snap_margin_mm(raw_mm, MARGIN_SNAP_TOLERANCE_MM)
                } else {
                    raw_mm
                };
                let target_px = self.paper.mm_to_px(target_mm);
                let clamped_px = target_px.clamp(min_px, max_px);
                self.paper.margin_bottom = clamped_px;
                self.margin_bottom_mm = if clamped_px == target_px {
                    target_mm
                } else {
                    self.paper.px_to_mm(clamped_px)
                };
                self.active_margin_profile = MarginProfile::Custom;
                true
            }
            DragTarget::DraggingScrollbar {
                initial_mouse_y,
                initial_scroll_y,
            } => {
                let dy = my - initial_mouse_y;
                let track_h = self.paper.h as f32;
                let total_h = self.total_virtual_height();
                let scroll_ratio = total_h / track_h;
                let max_scroll = (total_h - track_h).max(0.0);
                self.scroll_y =
                    (initial_scroll_y + (dy as f32 * scroll_ratio)).clamp(0.0, max_scroll);
                true
            }
        }
    }

    pub fn handle_mouse_down(
        &mut self,
        mx: isize,
        my: isize,
        session: &WorkspaceSession,
        fb_w: usize,
        fb_h: usize,
    ) -> bool {
        let cmd = self.hit_test_commands(mx, my, session, fb_w, fb_h);
        if cmd != CommandAction::None {
            self.pressed_cmd = cmd;
            return true;
        }

        if self.active_dropdown != ActiveDropdown::None {
            self.active_dropdown = ActiveDropdown::None;
            return true;
        }

        if let Some(guide_id) = self.hit_test_guides(mx, my) {
            if let Some(g) = self.guides.iter().find(|g| g.id == guide_id) {
                self.drag_target = DragTarget::DraggingExistingGuide {
                    guide_id,
                    current_pos: g.pos,
                    in_disposal_zone: false,
                };
                return true;
            }
        }

        let (hr_x, hr_y, hr_w, hr_h) = self.horizontal_ruler_rect();
        if mx >= hr_x && mx < hr_x + hr_w as isize && my >= hr_y && my < hr_y + hr_h as isize {
            let m_left_x = self.paper.x + self.paper.margin_left as isize;
            let m_right_x = self.paper.x + (self.paper.w - self.paper.margin_right) as isize;
            if (mx - m_left_x).abs() <= 6 {
                self.drag_target = DragTarget::DraggingMarginLeft { start_x: mx };
                return true;
            } else if (mx - m_right_x).abs() <= 6 {
                self.drag_target = DragTarget::DraggingMarginRight { start_x: mx };
                return true;
            } else {
                let raw_pos = my as f32 - self.paper.y as f32;
                self.drag_target = DragTarget::PullingNewHorizontal {
                    current_y: self.snap_coordinate(raw_pos, false),
                    in_disposal_zone: false,
                };
                return true;
            }
        }

        let (vr_x, vr_y, vr_w, vr_h) = self.vertical_ruler_rect();
        if mx >= vr_x && mx < vr_x + vr_w as isize && my >= vr_y && my < vr_y + vr_h as isize {
            let m_top_y = self.paper.y + self.paper.margin_top as isize;
            let m_bottom_y = self.paper.y + (self.paper.h - self.paper.margin_bottom) as isize;
            if (my - m_top_y).abs() <= 6 {
                self.drag_target = DragTarget::DraggingMarginTop { start_y: my };
                return true;
            } else if (my - m_bottom_y).abs() <= 6 {
                self.drag_target = DragTarget::DraggingMarginBottom { start_y: my };
                return true;
            } else {
                let raw_pos = mx as f32 - self.paper.x as f32;
                self.drag_target = DragTarget::PullingNewVertical {
                    current_x: self.snap_coordinate(raw_pos, true),
                    in_disposal_zone: false,
                };
                return true;
            }
        }

        let (sb_x, sb_y, sb_w, sb_h) = self.scrollbar_rect();
        if mx >= sb_x && mx < sb_x + sb_w as isize && my >= sb_y && my < sb_y + sb_h as isize {
            self.drag_target = DragTarget::DraggingScrollbar {
                initial_mouse_y: my,
                initial_scroll_y: self.scroll_y,
            };
            return true;
        }

        false
    }

    pub fn handle_mouse_up(
        &mut self,
        mx: isize,
        my: isize,
        session: &mut WorkspaceSession,
        fb_w: usize,
        fb_h: usize,
    ) -> CommandAction {
        let mut hit = self.hit_test_commands(mx, my, session, fb_w, fb_h);
        let pressed = self.pressed_cmd;
        self.pressed_cmd = CommandAction::None;

        if hit != pressed && pressed != CommandAction::None {
            if let Some(slot) = self.command_slots.iter().find(|s| s.action == pressed) {
                if slot.contains(mx, my, RELEASE_SLOP_PX) && self.is_slot_enabled(slot.action) {
                    hit = pressed;
                }
            }
        }

        if hit == pressed && hit != CommandAction::None {
            match hit {
                CommandAction::ToggleHelpGuide => {}
                CommandAction::ToggleExportMenu => {
                    self.active_dropdown = if self.active_dropdown == ActiveDropdown::Export {
                        ActiveDropdown::None
                    } else {
                        ActiveDropdown::Export
                    };
                }
                CommandAction::ToggleCitadelMenu => {
                    self.active_dropdown = if self.active_dropdown == ActiveDropdown::Citadel {
                        ActiveDropdown::None
                    } else {
                        ActiveDropdown::Citadel
                    };
                }
                CommandAction::ToggleFontMenu => {
                    self.active_dropdown = if self.active_dropdown == ActiveDropdown::FontChoice {
                        ActiveDropdown::None
                    } else {
                        ActiveDropdown::FontChoice
                    };
                }
                CommandAction::ToggleMathMenu => {
                    self.active_dropdown = if self.active_dropdown == ActiveDropdown::MathSymbols {
                        ActiveDropdown::None
                    } else {
                        ActiveDropdown::MathSymbols
                    };
                }
                CommandAction::ToggleListMenu => {
                    self.active_dropdown = if self.active_dropdown == ActiveDropdown::ListChoice {
                        ActiveDropdown::None
                    } else {
                        ActiveDropdown::ListChoice
                    };
                }
                CommandAction::ToggleInkwellMenu => {
                    self.active_dropdown = if self.active_dropdown == ActiveDropdown::Inkwell {
                        ActiveDropdown::None
                    } else {
                        ActiveDropdown::Inkwell
                    };
                }
                CommandAction::ToggleMarginMenu => {
                    self.active_dropdown = if self.active_dropdown == ActiveDropdown::MarginChoice {
                        ActiveDropdown::None
                    } else {
                        ActiveDropdown::MarginChoice
                    };
                }
                CommandAction::SelectFont(idx) => {
                    self.active_font_idx = idx.min(FOUNDRY_NAMES.len() - 1);
                    self.active_dropdown = ActiveDropdown::None;
                }
                CommandAction::SelectInk(ink) => {
                    self.active_ink = ink;
                    self.active_dropdown = ActiveDropdown::None;
                }
                CommandAction::SelectListKind(_) => {
                    self.active_dropdown = ActiveDropdown::None;
                }
                CommandAction::SelectMarginProfile(profile) => {
                    self.active_margin_profile = profile;
                    self.active_dropdown = ActiveDropdown::None;
                    let (ml_mm, mr_mm, mt_mm, mb_mm) = profile.default_mm();
                    self.margin_left_mm = ml_mm;
                    self.margin_right_mm = mr_mm;
                    self.margin_top_mm = mt_mm;
                    self.margin_bottom_mm = mb_mm;
                    self.apply_margins_from_mm();
                    session.active_tab_mut().apply_margin_profile(profile);
                }
                CommandAction::InsertMath(_)
                | CommandAction::SelectExport(_)
                | CommandAction::SelectCitadel(_)
                | CommandAction::DismissDropdown => {
                    self.active_dropdown = ActiveDropdown::None;
                }
                CommandAction::CycleLocale => {
                    self.locale = self.locale.cycle();
                }
                CommandAction::ToggleBold => self.is_bold_active = !self.is_bold_active,
                CommandAction::ToggleItalic => self.is_italic_active = !self.is_italic_active,
                CommandAction::SetAlignment(align) => self.active_alignment = align,
                CommandAction::ToggleSnap => self.snap_enabled = !self.snap_enabled,
                CommandAction::DecreaseFontSize => {
                    self.font_size_pt = self.font_size_pt.saturating_sub(1).max(8)
                }
                CommandAction::IncreaseFontSize => {
                    self.font_size_pt = (self.font_size_pt + 1).min(72)
                }
                CommandAction::SelectTab(idx) => {
                    session.select_tab(idx);
                }
                CommandAction::CloseTab(_) => {}
                CommandAction::NewTab => {
                    session.create_neutral_tab();
                }
                _ => {}
            }
            return hit;
        }

        match self.drag_target {
            DragTarget::PullingNewHorizontal {
                current_y,
                in_disposal_zone,
            } => {
                if !in_disposal_zone {
                    self.guides.push(CyanGuide {
                        id: self.next_guide_id,
                        is_vertical: false,
                        pos: current_y,
                    });
                    self.next_guide_id += 1;
                }
            }
            DragTarget::PullingNewVertical {
                current_x,
                in_disposal_zone,
            } => {
                if !in_disposal_zone {
                    self.guides.push(CyanGuide {
                        id: self.next_guide_id,
                        is_vertical: true,
                        pos: current_x,
                    });
                    self.next_guide_id += 1;
                }
            }
            DragTarget::DraggingExistingGuide {
                guide_id,
                current_pos,
                in_disposal_zone,
            } => {
                if in_disposal_zone {
                    self.guides.retain(|g| g.id != guide_id);
                } else if let Some(g) = self.guides.iter_mut().find(|g| g.id == guide_id) {
                    g.pos = current_pos;
                }
            }
            DragTarget::DraggingMarginLeft { .. }
            | DragTarget::DraggingMarginRight { .. }
            | DragTarget::DraggingMarginTop { .. }
            | DragTarget::DraggingMarginBottom { .. } => {
                let tab = session.active_tab_mut();
                tab.margin_profile = MarginProfile::Custom;
                tab.margin_left_mm = self.margin_left_mm;
                tab.margin_right_mm = self.margin_right_mm;
                tab.margin_top_mm = self.margin_top_mm;
                tab.margin_bottom_mm = self.margin_bottom_mm;
                tab.is_dirty = true;
            }
            _ => {}
        }

        self.drag_target = DragTarget::None;
        CommandAction::None
    }

    pub fn handle_mouse_wheel(&mut self, delta_y: f32) {
        let max_scroll = (self.total_virtual_height() - self.paper.h as f32).max(0.0);
        self.scroll_y = (self.scroll_y - delta_y * 42.0).clamp(0.0, max_scroll);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &self,
        fb: &mut [u32],
        fb_w: usize,
        fb_h: usize,
        pal: &DeskPalette,
        glyph_cache: &mut GlyphCache,
        font_ui: &Font,
        session: &WorkspaceSession,
        word_count: usize,
        char_count: usize,
        plateau_alpha: f32,
        is_dark_mode: bool,
        is_noise_active: bool,
        status_toast: Option<(&str, bool)>,
    ) {
        if fb_w < 200 || fb_h < 200 || plateau_alpha <= 0.005 {
            return;
        }

        let shadow_alpha = (16.0 * plateau_alpha).round() as usize;
        if shadow_alpha > 0 {
            draw_plateau_shadow(
                fb,
                fb_w,
                fb_h,
                self.desk_x,
                self.desk_y,
                self.desk_w,
                self.desk_h,
                16,
            );
        }

        fill_rect(
            fb,
            fb_w,
            fb_h,
            self.desk_x,
            self.desk_y,
            self.desk_w,
            self.desk_h,
            pal.desk_bg,
        );
        draw_rect_border(
            fb,
            fb_w,
            fb_h,
            self.desk_x,
            self.desk_y,
            self.desk_w,
            self.desk_h,
            pal.desk_border,
        );

        self.render_command_horizon(
            fb,
            fb_w,
            fb_h,
            pal,
            glyph_cache,
            font_ui,
            is_dark_mode,
            is_noise_active,
        );
        self.render_docked_tab_strip(fb, fb_w, fb_h, pal, glyph_cache, font_ui, session);
        self.render_discrete_pages(fb, fb_w, fb_h, pal);
        self.render_scrollbar(fb, fb_w, fb_h, pal);
        self.render_telemetry_horizon(
            fb,
            fb_w,
            fb_h,
            pal,
            glyph_cache,
            font_ui,
            word_count,
            char_count,
            status_toast,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn render_command_horizon(
        &self,
        fb: &mut [u32],
        fb_w: usize,
        fb_h: usize,
        pal: &DeskPalette,
        glyph_cache: &mut GlyphCache,
        font: &Font,
        is_dark_mode: bool,
        is_noise_active: bool,
    ) {
        let (tb_x, tb_y, tb_w, tb_h) = self.command_bar_rect();
        fill_rect(fb, fb_w, fb_h, tb_x, tb_y, tb_w, tb_h, pal.btn_bg);
        draw_rect_border(fb, fb_w, fb_h, tb_x, tb_y, tb_w, tb_h, pal.btn_border);

        let ribbon_right = tb_x + tb_w as isize;

        for &sep_x in &self.separator_xs {
            if sep_x >= ribbon_right - 2 {
                break;
            }
            draw_hairline_v(
                fb,
                fb_w,
                fb_h,
                sep_x,
                tb_y + 5,
                tb_y + tb_h as isize - 5,
                pal.separator,
            );
        }

        if self.font_size_label_x + (self.font_size_label_w as isize) <= ribbon_right {
            let mut size_buf = StackBuf::<16>::new();
            let _ = write!(size_buf, "{}pt", self.font_size_pt);
            let size_str = size_buf.as_str();
            let stw = calculate_text_width(font, size_str, 11.0);
            let stx = self.font_size_label_x
                + ((self.font_size_label_w as isize - stw.round() as isize) / 2);
            glyph_cache.draw_ui_text(
                fb,
                fb_w,
                fb_h,
                font,
                size_str,
                stx,
                tb_y + 19,
                11.0,
                pal.btn_text,
            );
        }

        for slot in &self.command_slots {
            if slot.w == 0 || slot.x + slot.w as isize > ribbon_right {
                break;
            }

            let is_enabled = self.is_slot_enabled(slot.action);
            let is_active = self.is_slot_active(slot.action, is_dark_mode, is_noise_active);
            let is_hover = self.hovered_cmd == slot.action && is_enabled;
            let is_pressed = self.pressed_cmd == slot.action && is_enabled;

            match slot.kind {
                SlotKind::ThemeIcon => {
                    self.render_theme_toggle(
                        fb,
                        fb_w,
                        fb_h,
                        slot.x,
                        slot.y,
                        slot.w,
                        slot.h,
                        pal,
                        is_dark_mode,
                        is_hover,
                        is_pressed,
                    );
                }
                SlotKind::NoiseIcon => {
                    self.render_noise_toggle(
                        fb,
                        fb_w,
                        fb_h,
                        slot.x,
                        slot.y,
                        slot.w,
                        slot.h,
                        pal,
                        is_noise_active,
                        is_hover,
                        is_pressed,
                    );
                }
                SlotKind::InkButton => {
                    let bg = if is_pressed || is_active {
                        pal.btn_active
                    } else if is_hover {
                        pal.btn_hover
                    } else {
                        pal.btn_bg
                    };
                    let border = if is_active {
                        pal.gold_accent
                    } else if is_hover {
                        pal.cobalt_accent
                    } else {
                        pal.btn_border
                    };
                    let text_col = if is_hover || is_active {
                        pal.btn_text_hover
                    } else {
                        pal.btn_text
                    };

                    fill_rect(fb, fb_w, fb_h, slot.x, slot.y, slot.w, slot.h, bg);
                    draw_rect_border(fb, fb_w, fb_h, slot.x, slot.y, slot.w, slot.h, border);
                    if is_active {
                        draw_hairline_h(
                            fb,
                            fb_w,
                            fb_h,
                            slot.x + 2,
                            slot.x + slot.w as isize - 2,
                            slot.y + slot.h as isize - 2,
                            pal.gold_accent,
                        );
                    }

                    let dot_x = slot.x + 10;
                    let dot_y = slot.y + 12;
                    for dy in -3..=3 {
                        for dx in -3..=3 {
                            if dx * dx + dy * dy <= 9 {
                                set_pixel(fb, fb_w, fb_h, dot_x + dx, dot_y + dy, self.active_ink);
                            }
                        }
                    }

                    let label = self.slot_label(slot.action);
                    glyph_cache.draw_ui_text(
                        fb,
                        fb_w,
                        fb_h,
                        font,
                        label,
                        slot.x + 18,
                        slot.y + 16,
                        11.0,
                        text_col,
                    );
                }
                SlotKind::TextButton => {
                    let bg = if !is_enabled {
                        pal.btn_disabled
                    } else if is_pressed || is_active {
                        pal.btn_active
                    } else if is_hover {
                        pal.btn_hover
                    } else {
                        pal.btn_bg
                    };

                    let border = if is_active {
                        pal.gold_accent
                    } else if is_hover {
                        pal.cobalt_accent
                    } else {
                        pal.btn_border
                    };
                    let text_col = if !is_enabled {
                        pal.btn_text_disabled
                    } else if is_hover || is_active {
                        pal.btn_text_hover
                    } else {
                        pal.btn_text
                    };

                    fill_rect(fb, fb_w, fb_h, slot.x, slot.y, slot.w, slot.h, bg);
                    draw_rect_border(fb, fb_w, fb_h, slot.x, slot.y, slot.w, slot.h, border);
                    if is_active && is_enabled {
                        draw_hairline_h(
                            fb,
                            fb_w,
                            fb_h,
                            slot.x + 2,
                            slot.x + slot.w as isize - 2,
                            slot.y + slot.h as isize - 2,
                            pal.gold_accent,
                        );
                    }

                    let label = self.slot_label(slot.action);
                    let tw = calculate_text_width(font, label, 11.0);
                    let tx = slot.x + ((slot.w as isize - tw.round() as isize) / 2);
                    glyph_cache.draw_ui_text(
                        fb,
                        fb_w,
                        fb_h,
                        font,
                        label,
                        tx,
                        slot.y + 16,
                        11.0,
                        text_col,
                    );
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_docked_tab_strip(
        &self,
        fb: &mut [u32],
        fb_w: usize,
        fb_h: usize,
        pal: &DeskPalette,
        glyph_cache: &mut GlyphCache,
        font: &Font,
        session: &WorkspaceSession,
    ) {
        let (tab_strip_x, tab_strip_y, tab_strip_w, tab_strip_h) = self.tab_strip_rect();
        fill_rect(
            fb,
            fb_w,
            fb_h,
            tab_strip_x,
            tab_strip_y,
            tab_strip_w,
            tab_strip_h,
            pal.desk_bg,
        );
        draw_rect_border(
            fb,
            fb_w,
            fb_h,
            tab_strip_x,
            tab_strip_y,
            tab_strip_w,
            tab_strip_h,
            pal.tab_border,
        );

        let mut pen_x = tab_strip_x + 4;
        let tab_h = tab_strip_h.saturating_sub(2);
        let tab_y = tab_strip_y + 1;

        for (idx, tab) in session.tabs.iter().enumerate() {
            let is_active = idx == session.active_tab_idx;
            let disp_title = tab.tab_display_title();
            let tw = 120.min(disp_title.len() * 8 + 38);

            let bg = if is_active {
                pal.tab_bg_active
            } else {
                pal.tab_bg_inactive
            };
            let border = if is_active {
                pal.gold_accent
            } else {
                pal.tab_border
            };
            let text_col = if is_active {
                pal.btn_text_hover
            } else {
                pal.btn_text
            };

            fill_rect(fb, fb_w, fb_h, pen_x, tab_y, tw, tab_h, bg);
            draw_rect_border(fb, fb_w, fb_h, pen_x, tab_y, tw, tab_h, border);

            if is_active {
                draw_hairline_h(
                    fb,
                    fb_w,
                    fb_h,
                    pen_x + 1,
                    pen_x + tw as isize - 1,
                    tab_y,
                    pal.gold_accent,
                );
            }

            glyph_cache.draw_ui_text(
                fb,
                fb_w,
                fb_h,
                font,
                &disp_title,
                pen_x + 8,
                tab_y + 16,
                10.5,
                text_col,
            );

            if tab.is_dirty {
                set_pixel(
                    fb,
                    fb_w,
                    fb_h,
                    pen_x + tw as isize - 22,
                    tab_y + 11,
                    pal.gold_accent,
                );
            }

            let close_col = if is_active {
                pal.status_text
            } else {
                pal.tab_border
            };
            glyph_cache.draw_ui_text(
                fb,
                fb_w,
                fb_h,
                font,
                "x",
                pen_x + tw as isize - 14,
                tab_y + 16,
                10.0,
                close_col,
            );
            pen_x += tw as isize + 3;
        }

        if session.tabs.len() < MAX_DOCUMENT_TABS {
            fill_rect(fb, fb_w, fb_h, pen_x, tab_y, 24, tab_h, pal.btn_bg);
            draw_rect_border(fb, fb_w, fb_h, pen_x, tab_y, 24, tab_h, pal.btn_border);
            glyph_cache.draw_ui_text(
                fb,
                fb_w,
                fb_h,
                font,
                "+",
                pen_x + 8,
                tab_y + 16,
                12.0,
                pal.btn_text,
            );
        }
    }

    fn render_discrete_pages(&self, fb: &mut [u32], fb_w: usize, fb_h: usize, pal: &DeskPalette) {
        let gap = self.paper.page_gap_px();
        let page_h = self.paper.h;
        let viewport_top = self.paper.y;
        let viewport_bottom = self.paper.y + self.paper.h as isize;

        for p in 0..self.total_pages {
            let page_y = (self.paper.y as f32 + (p as f32 * (page_h + gap) as f32) - self.scroll_y)
                .round() as isize;
            let page_end_y = page_y + page_h as isize;

            if page_end_y < viewport_top || page_y > viewport_bottom {
                continue;
            }

            let draw_y0 = page_y.max(viewport_top);
            let draw_y1 = page_end_y.min(viewport_bottom);
            let draw_h = (draw_y1 - draw_y0).max(0) as usize;

            if draw_h > 0 {
                fill_rect(
                    fb,
                    fb_w,
                    fb_h,
                    self.paper.x,
                    draw_y0,
                    self.paper.w,
                    draw_h,
                    pal.paper_bg,
                );
                draw_rect_border(
                    fb,
                    fb_w,
                    fb_h,
                    self.paper.x,
                    draw_y0,
                    self.paper.w,
                    draw_h,
                    pal.paper_border,
                );

                let m_x0 = self.paper.x + self.paper.margin_left as isize;
                let m_x1 = self.paper.x + (self.paper.w - self.paper.margin_right) as isize;
                let m_y0 = page_y + self.paper.margin_top as isize;
                let m_y1 = page_y + (page_h - self.paper.margin_bottom) as isize;

                if m_y0 >= viewport_top && m_y0 <= viewport_bottom {
                    draw_dotted_h(fb, fb_w, fb_h, m_x0, m_x1, m_y0, pal.margin_dots, 4);
                }
                if m_y1 >= viewport_top && m_y1 <= viewport_bottom {
                    draw_dotted_h(fb, fb_w, fb_h, m_x0, m_x1, m_y1, pal.margin_dots, 4);
                }
                draw_dotted_v(
                    fb,
                    fb_w,
                    fb_h,
                    m_x0,
                    m_y0.max(viewport_top),
                    m_y1.min(viewport_bottom),
                    pal.margin_dots,
                    4,
                );
                draw_dotted_v(
                    fb,
                    fb_w,
                    fb_h,
                    m_x1,
                    m_y0.max(viewport_top),
                    m_y1.min(viewport_bottom),
                    pal.margin_dots,
                    4,
                );
            }
        }
    }

    pub fn render_dropdown_overlays(
        &self,
        fb: &mut [u32],
        fb_w: usize,
        fb_h: usize,
        pal: &DeskPalette,
        glyph_cache: &mut GlyphCache,
        font: &Font,
    ) {
        if self.active_dropdown != ActiveDropdown::None {
            let (dx, dy, dw, dh) = self.dropdown_rect(self.active_dropdown);
            draw_plateau_shadow(fb, fb_w, fb_h, dx, dy, dw, dh, 14);
            fill_rect(fb, fb_w, fb_h, dx, dy, dw, dh, pal.dropdown_bg);
            draw_rect_border(fb, fb_w, fb_h, dx, dy, dw, dh, pal.dropdown_border);

            match self.active_dropdown {
                ActiveDropdown::Export => {
                    let items = [
                        "Export ISO PDF/A-3b",
                        "Export Word (.docx)",
                        "Export OpenDoc (.odt)",
                        "Export LaTeX (.tex)",
                        "Export Markdown (.md)",
                        "Export Plain Text (.txt)",
                    ];
                    for (i, &label) in items.iter().enumerate() {
                        let iy = dy + 4 + (i as isize * 22);
                        glyph_cache.draw_ui_text(
                            fb,
                            fb_w,
                            fb_h,
                            font,
                            label,
                            dx + 12,
                            iy + 15,
                            11.0,
                            pal.btn_text,
                        );
                    }
                }
                ActiveDropdown::Citadel => {
                    let items = ["Open Vault...", "Seal to Vault"];
                    for (i, &label) in items.iter().enumerate() {
                        let iy = dy + 4 + (i as isize * 22);
                        glyph_cache.draw_ui_text(
                            fb,
                            fb_w,
                            fb_h,
                            font,
                            label,
                            dx + 12,
                            iy + 15,
                            11.0,
                            pal.btn_text,
                        );
                    }
                }
                ActiveDropdown::FontChoice => {
                    for (i, &name) in FOUNDRY_NAMES.iter().enumerate() {
                        let iy = dy + 4 + (i as isize * 22);
                        let col = if i == self.active_font_idx {
                            pal.gold_accent
                        } else {
                            pal.btn_text
                        };
                        glyph_cache.draw_ui_text(
                            fb,
                            fb_w,
                            fb_h,
                            font,
                            name,
                            dx + 12,
                            iy + 15,
                            11.0,
                            col,
                        );
                    }
                }
                ActiveDropdown::MathSymbols => {
                    let items = [
                        "\\frac{a}{b} (Fraction)",
                        "\\sqrt{x} (Radical)",
                        "\\int (Integral)",
                        "\\sum (Summation)",
                        "\\partial (Partial Diff)",
                        "\\alpha (Greek Alpha)",
                        "\\beta (Greek Beta)",
                        "\\pi (Greek Pi)",
                        "\\infty (Infinity)",
                    ];
                    for (i, &label) in items.iter().enumerate() {
                        let iy = dy + 4 + (i as isize * 22);
                        glyph_cache.draw_ui_text(
                            fb,
                            fb_w,
                            fb_h,
                            font,
                            label,
                            dx + 12,
                            iy + 15,
                            11.0,
                            pal.btn_text,
                        );
                    }
                }
                ActiveDropdown::ListChoice => {
                    let items = [
                        "None (Standard Prose)",
                        "• Itemize (Bullets)",
                        "1. Enumerate (Numbered)",
                    ];
                    for (i, &label) in items.iter().enumerate() {
                        let iy = dy + 4 + (i as isize * 22);
                        glyph_cache.draw_ui_text(
                            fb,
                            fb_w,
                            fb_h,
                            font,
                            label,
                            dx + 12,
                            iy + 15,
                            11.0,
                            pal.btn_text,
                        );
                    }
                }
                ActiveDropdown::Inkwell => {
                    for row in 0..2 {
                        for col in 0..4 {
                            let idx = row * 4 + col;
                            let color = INKS_DAY[idx];
                            let cx = dx + 18 + (col as isize * 22);
                            let cy = dy + 18 + (row as isize * 22);
                            for pdy in -7..=7 {
                                for pdx in -7..=7 {
                                    let d2 = pdx * pdx + pdy * pdy;
                                    if d2 <= 49 {
                                        let c = if self.active_ink == color
                                            && (34..=49).contains(&d2)
                                        {
                                            pal.gold_accent
                                        } else {
                                            color
                                        };
                                        set_pixel(fb, fb_w, fb_h, cx + pdx, cy + pdy, c);
                                    }
                                }
                            }
                        }
                    }
                }
                ActiveDropdown::MarginChoice => {
                    let items = [
                        "ISO Standard (20mm)",
                        "Offset Bleed (3mm)",
                        "Flyer Safe (5mm)",
                        "Poster Display (10mm)",
                        "Book Gutter (28mm)",
                    ];
                    for (i, &label) in items.iter().enumerate() {
                        let iy = dy + 4 + (i as isize * 22);
                        glyph_cache.draw_ui_text(
                            fb,
                            fb_w,
                            fb_h,
                            font,
                            label,
                            dx + 12,
                            iy + 15,
                            11.0,
                            pal.btn_text,
                        );
                    }
                }
                ActiveDropdown::None => {}
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_theme_toggle(
        &self,
        fb: &mut [u32],
        fb_w: usize,
        fb_h: usize,
        x: isize,
        y: isize,
        w: usize,
        h: usize,
        pal: &DeskPalette,
        is_dark: bool,
        is_hover: bool,
        is_pressed: bool,
    ) {
        let bg = if is_pressed {
            pal.btn_active
        } else if is_hover {
            pal.btn_hover
        } else {
            pal.btn_bg
        };
        let border = if is_dark || is_hover {
            pal.gold_accent
        } else {
            pal.btn_border
        };

        fill_rect(fb, fb_w, fb_h, x, y, w, h, bg);
        draw_rect_border(fb, fb_w, fb_h, x, y, w, h, border);

        let cx = x + (w as isize) / 2;
        let cy = y + (h as isize) / 2;
        let glyph_col = if is_dark {
            pal.gold_accent
        } else {
            pal.btn_text
        };

        for dy in -5..=5 {
            for dx in -5..=5 {
                let d2 = dx * dx + dy * dy;
                if (16..=26).contains(&d2) || (dx <= 0 && d2 <= 20) {
                    set_pixel(fb, fb_w, fb_h, cx + dx, cy + dy, glyph_col);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_noise_toggle(
        &self,
        fb: &mut [u32],
        fb_w: usize,
        fb_h: usize,
        x: isize,
        y: isize,
        w: usize,
        h: usize,
        pal: &DeskPalette,
        is_active: bool,
        is_hover: bool,
        is_pressed: bool,
    ) {
        let bg = if is_pressed {
            pal.btn_active
        } else if is_hover {
            pal.btn_hover
        } else {
            pal.btn_bg
        };
        let border = if is_active || is_hover {
            pal.gold_accent
        } else {
            pal.btn_border
        };

        fill_rect(fb, fb_w, fb_h, x, y, w, h, bg);
        draw_rect_border(fb, fb_w, fb_h, x, y, w, h, border);

        let cx = x + (w as isize) / 2;
        let cy = y + (h as isize) / 2;
        let glyph_col = if is_active {
            pal.gold_accent
        } else {
            pal.btn_text
        };

        for dy in -4..=4 {
            set_pixel(fb, fb_w, fb_h, cx - 4, cy + dy, glyph_col);
        }
        for dy in -2..=4 {
            set_pixel(fb, fb_w, fb_h, cx, cy + dy, glyph_col);
        }
        for dy in 0..=4 {
            set_pixel(fb, fb_w, fb_h, cx + 4, cy + dy, glyph_col);
        }
    }

    fn render_scrollbar(&self, fb: &mut [u32], fb_w: usize, fb_h: usize, pal: &DeskPalette) {
        let (sb_x, sb_y, sb_w, sb_h) = self.scrollbar_rect();
        fill_rect(fb, fb_w, fb_h, sb_x, sb_y, sb_w, sb_h, pal.scrollbar_track);

        let total_h = self.total_virtual_height();
        let visible_ratio =
            (self.paper.h as f32 / total_h.max(self.paper.h as f32)).clamp(0.10, 1.0);
        let thumb_h = ((sb_h as f32) * visible_ratio).round() as usize;

        let max_scroll = (total_h - self.paper.h as f32).max(1.0);
        let scroll_progress = (self.scroll_y / max_scroll).clamp(0.0, 1.0);
        let thumb_y =
            sb_y + ((sb_h.saturating_sub(thumb_h) as f32) * scroll_progress).round() as isize;

        fill_rect(
            fb,
            fb_w,
            fb_h,
            sb_x,
            thumb_y,
            sb_w,
            thumb_h,
            pal.scrollbar_thumb,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn render_telemetry_horizon(
        &self,
        fb: &mut [u32],
        fb_w: usize,
        fb_h: usize,
        pal: &DeskPalette,
        glyph_cache: &mut GlyphCache,
        font: &Font,
        word_count: usize,
        char_count: usize,
        status_toast: Option<(&str, bool)>,
    ) {
        let bar_y = self.desk_y + self.desk_h as isize - 36;
        if bar_y + 30 >= fb_h as isize {
            return;
        }

        let line_x0 = self.desk_x + 24;
        let line_x1 = self.desk_x + self.desk_w as isize - 24;
        draw_hairline_h(fb, fb_w, fb_h, line_x0, line_x1, bar_y, pal.desk_border);

        let align_str = match self.active_alignment {
            TextAlign::Left => "Left",
            TextAlign::Center => "Center",
            TextAlign::Right => "Right",
            TextAlign::Justify => "Justified",
        };

        let mut tel_buf = StackBuf::<256>::new();
        let _ = write!(
            tel_buf,
            "{}: {}  |  {}: {}  |  {} pt  |  {}  |  Align: {}  |  Snap: {}  |  {}: {}  |  Preset: {}",
            self.locale.words_label(),
            word_count,
            self.locale.chars_label(),
            char_count,
            self.font_size_pt,
            FOUNDRY_NAMES[self.active_font_idx.min(FOUNDRY_NAMES.len() - 1)],
            align_str,
            if self.snap_enabled { "ON" } else { "OFF" },
            self.locale.pages_label(),
            self.total_pages,
            self.active_margin_profile.label()
        );

        glyph_cache.draw_ui_text(
            fb,
            fb_w,
            fb_h,
            font,
            tel_buf.as_str(),
            line_x0 + 10,
            bar_y + 20,
            11.5,
            pal.status_text,
        );

        if let Some((msg, is_err)) = status_toast {
            let tw = calculate_text_width(font, msg, 11.0).ceil() as usize;
            let pill_w = (tw + 24).min(self.desk_w / 2);
            let pill_x = line_x1 - pill_w as isize;
            let pill_y = bar_y + 4;
            let border = if is_err {
                pal.guide_delete_warn
            } else {
                pal.gold_accent
            };
            let text_col = if is_err {
                pal.guide_delete_warn
            } else {
                pal.btn_text_hover
            };
            fill_rect(fb, fb_w, fb_h, pill_x, pill_y, pill_w, 24, pal.dropdown_bg);
            draw_rect_border(fb, fb_w, fb_h, pill_x, pill_y, pill_w, 24, border);
            glyph_cache.draw_ui_text(
                fb,
                fb_w,
                fb_h,
                font,
                msg,
                pill_x + 12,
                pill_y + 16,
                11.0,
                text_col,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_rulers(
        &self,
        fb: &mut [u32],
        fb_w: usize,
        fb_h: usize,
        pal: &DeskPalette,
        glyph_cache: &mut GlyphCache,
        font_ui: &Font,
        mx: isize,
        my: isize,
    ) {
        if fb_w < 100 || fb_h < 100 || self.paper.w == 0 || self.paper.h == 0 {
            return;
        }
        let px_per_mm = self.paper.px_per_mm();

        let (hr_x, hr_y, hr_w, hr_h) = self.horizontal_ruler_rect();
        fill_rect(fb, fb_w, fb_h, hr_x, hr_y, hr_w, hr_h, pal.ruler_bg);
        draw_rect_border(fb, fb_w, fb_h, hr_x, hr_y, hr_w, hr_h, pal.ruler_border);

        let bottom_hairline_y = hr_y + hr_h as isize - 1;
        for mm in 0..=A4_WIDTH_MM as i32 {
            let tx = hr_x + (mm as f32 * px_per_mm).round() as isize;
            if tx >= hr_x && tx < hr_x + hr_w as isize {
                let (tick_len, tick_col) = if mm % 10 == 0 {
                    (9, pal.tick_major)
                } else if mm % 5 == 0 {
                    (6, pal.tick_medium)
                } else {
                    (3, pal.tick_minor)
                };
                draw_hairline_v(
                    fb,
                    fb_w,
                    fb_h,
                    tx,
                    bottom_hairline_y - tick_len + 1,
                    bottom_hairline_y + 1,
                    tick_col,
                );
                if mm % 10 == 0
                    && mm > 0
                    && mm < A4_WIDTH_MM as i32
                    && (tx + 16) < (hr_x + hr_w as isize)
                {
                    let label = RULER_10_LABELS[(mm / 10) as usize];
                    glyph_cache.draw_ui_text(
                        fb,
                        fb_w,
                        fb_h,
                        font_ui,
                        label,
                        tx + 2,
                        hr_y + 10,
                        8.5,
                        pal.ruler_text,
                    );
                }
            }
        }

        let m_left_x = self.paper.x + self.paper.margin_left as isize;
        let m_right_x = self.paper.x + (self.paper.w - self.paper.margin_right) as isize;
        draw_vernier_clamp_v(fb, fb_w, fb_h, m_left_x, hr_y, hr_h, pal.vernier_clamp);
        draw_vernier_clamp_v(fb, fb_w, fb_h, m_right_x, hr_y, hr_h, pal.vernier_clamp);

        let (vr_x, vr_y, vr_w, vr_h) = self.vertical_ruler_rect();
        fill_rect(fb, fb_w, fb_h, vr_x, vr_y, vr_w, vr_h, pal.ruler_bg);
        draw_rect_border(fb, fb_w, fb_h, vr_x, vr_y, vr_w, vr_h, pal.ruler_border);

        let right_hairline_x = vr_x + vr_w as isize - 1;
        for mm in 0..=A4_HEIGHT_MM as i32 {
            let ty = vr_y + (mm as f32 * px_per_mm).round() as isize;
            if ty >= vr_y && ty < vr_y + vr_h as isize {
                let (tick_len, tick_col) = if mm % 10 == 0 {
                    (9, pal.tick_major)
                } else if mm % 5 == 0 {
                    (6, pal.tick_medium)
                } else {
                    (3, pal.tick_minor)
                };
                draw_hairline_h(
                    fb,
                    fb_w,
                    fb_h,
                    right_hairline_x - tick_len + 1,
                    right_hairline_x + 1,
                    ty,
                    tick_col,
                );
                if mm % 10 == 0
                    && mm > 0
                    && mm < A4_HEIGHT_MM as i32
                    && (ty + 8) < (vr_y + vr_h as isize)
                {
                    let label = RULER_10_LABELS[(mm / 10) as usize];
                    glyph_cache.draw_ui_text(
                        fb,
                        fb_w,
                        fb_h,
                        font_ui,
                        label,
                        vr_x + 2,
                        ty - 2,
                        8.5,
                        pal.ruler_text,
                    );
                }
            }
        }

        let m_top_y = self.paper.y + self.paper.margin_top as isize;
        let m_bottom_y = self.paper.y + (self.paper.h - self.paper.margin_bottom) as isize;
        draw_vernier_clamp_h(fb, fb_w, fb_h, vr_x, m_top_y, vr_w, pal.vernier_clamp);
        draw_vernier_clamp_h(fb, fb_w, fb_h, vr_x, m_bottom_y, vr_w, pal.vernier_clamp);

        if mx >= self.paper.x && mx < self.paper.x + self.paper.w as isize {
            draw_hairline_v(
                fb,
                fb_w,
                fb_h,
                mx,
                hr_y,
                hr_y + hr_h as isize,
                pal.indicator_hairline,
            );
        }
        if my >= self.paper.y && my < self.paper.y + self.paper.h as isize {
            draw_hairline_h(
                fb,
                fb_w,
                fb_h,
                vr_x,
                vr_x + vr_w as isize,
                my,
                pal.indicator_hairline,
            );
        }
    }

    pub fn render_guides(
        &self,
        fb: &mut [u32],
        fb_w: usize,
        fb_h: usize,
        pal: &DeskPalette,
        mx: isize,
        my: isize,
    ) {
        if fb_w == 0 || fb_h == 0 {
            return;
        }
        let dragging_id = match self.drag_target {
            DragTarget::DraggingExistingGuide { guide_id, .. } => Some(guide_id),
            _ => None,
        };

        for guide in &self.guides {
            let is_dragged = dragging_id == Some(guide.id);
            let is_hovered = self.hovered_guide == Some(guide.id) && !is_dragged;
            let (disp_pos, in_disposal) = if is_dragged {
                match self.drag_target {
                    DragTarget::DraggingExistingGuide {
                        current_pos,
                        in_disposal_zone,
                        ..
                    } => (current_pos, in_disposal_zone),
                    _ => (guide.pos, false),
                }
            } else {
                (guide.pos, false)
            };

            let color = if in_disposal {
                pal.guide_delete_warn
            } else if is_dragged || is_hovered {
                pal.guide_hover
            } else {
                pal.guide_cyan
            };
            if guide.is_vertical {
                let gx = (self.paper.x as f32 + disp_pos).round() as isize;
                draw_hairline_v(fb, fb_w, fb_h, gx, 0, fb_h as isize, color);
                if is_hovered || is_dragged {
                    let hy = if is_dragged {
                        my
                    } else {
                        my.clamp(self.paper.y, self.paper.y + self.paper.h as isize)
                    };
                    draw_diamond_handle(fb, fb_w, fb_h, gx, hy, color);
                }
            } else {
                let gy = (self.paper.y as f32 + disp_pos).round() as isize;
                draw_hairline_h(fb, fb_w, fb_h, 0, fb_w as isize, gy, color);
                if is_hovered || is_dragged {
                    let hx = if is_dragged {
                        mx
                    } else {
                        mx.clamp(self.paper.x, self.paper.x + self.paper.w as isize)
                    };
                    draw_diamond_handle(fb, fb_w, fb_h, hx, gy, color);
                }
            }
        }

        match self.drag_target {
            DragTarget::PullingNewHorizontal {
                current_y,
                in_disposal_zone,
            } => {
                let gy = (self.paper.y as f32 + current_y).round() as isize;
                let color = if in_disposal_zone {
                    pal.guide_delete_warn
                } else {
                    pal.guide_hover
                };
                draw_hairline_h(fb, fb_w, fb_h, 0, fb_w as isize, gy, color);
                draw_diamond_handle(fb, fb_w, fb_h, mx, gy, color);
            }
            DragTarget::PullingNewVertical {
                current_x,
                in_disposal_zone,
            } => {
                let gx = (self.paper.x as f32 + current_x).round() as isize;
                let color = if in_disposal_zone {
                    pal.guide_delete_warn
                } else {
                    pal.guide_hover
                };
                draw_hairline_v(fb, fb_w, fb_h, gx, 0, fb_h as isize, color);
                draw_diamond_handle(fb, fb_w, fb_h, gx, my, color);
            }
            _ => {}
        }
    }
}

#[inline(always)]
fn draw_diamond_handle(fb: &mut [u32], fb_w: usize, fb_h: usize, cx: isize, cy: isize, color: u32) {
    const RADIUS: isize = 3;
    for dy in -RADIUS..=RADIUS {
        let py = cy + dy;
        let span = RADIUS - dy.abs();
        for dx in -span..=span {
            let px = cx + dx;
            set_pixel(fb, fb_w, fb_h, px, py, color);
        }
    }
}

#[inline(always)]
fn draw_vernier_clamp_v(
    fb: &mut [u32],
    fb_w: usize,
    fb_h: usize,
    x: isize,
    y: isize,
    h: usize,
    color: u32,
) {
    draw_hairline_v(fb, fb_w, fb_h, x, y, y + h as isize, color);
    set_pixel(fb, fb_w, fb_h, x - 1, y, color);
    set_pixel(fb, fb_w, fb_h, x + 1, y, color);
    set_pixel(fb, fb_w, fb_h, x - 1, y + h as isize - 1, color);
    set_pixel(fb, fb_w, fb_h, x + 1, y + h as isize - 1, color);
}

#[inline(always)]
fn draw_vernier_clamp_h(
    fb: &mut [u32],
    fb_w: usize,
    fb_h: usize,
    x: isize,
    y: isize,
    w: usize,
    color: u32,
) {
    draw_hairline_h(fb, fb_w, fb_h, x, x + w as isize, y, color);
    set_pixel(fb, fb_w, fb_h, x, y - 1, color);
    set_pixel(fb, fb_w, fb_h, x, y + 1, color);
    set_pixel(fb, fb_w, fb_h, x + w as isize - 1, y - 1, color);
    set_pixel(fb, fb_w, fb_h, x + w as isize - 1, y + 1, color);
}

fn calculate_text_width(font: &Font, text: &str, px_size: f32) -> f32 {
    let mut w = 0.0;
    for ch in text.chars() {
        w += font.metrics(ch, px_size).advance_width;
    }
    w
}
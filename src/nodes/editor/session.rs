//! THE SCRIBE // NODE 04: WORKSPACE SESSION, MULTI-TAB CODEX & UNDO RING
//! Centennial Standard 2098 | ENMEICORP Doneware Invariance
//!
//! Sovereign Master Session Engine:
//! - Neutral Document Model: Documents begin as pure in-memory Codexes.
//! - Dual Prose & Illumination Undo Ring: Coalescing Undo/Redo for text runs AND plates.
//! - Canonical Rich Clipboard: Lossless style preservation (Fonts, Inks, Sizes).
//! - Unified Plate Clipboard: Copy/Paste of Illuminated Plates across tabs via Arc<[u32]>.
//! - Smart Title Truncation (16 chars + "…" with extension preservation).
//! - Metrological Print Profiles: 3mm Bleed, 5mm Flyer, 20mm ISO, 28mm Book Gutter.

use super::richtext::{AttributedBuffer, EmbeddedPlate};
use std::path::PathBuf;
use std::time::Instant;

pub const MARGIN_OFFSET_BLEED_MM: f32 = 3.0;
pub const MARGIN_FLYER_SAFE_MM: f32 = 5.0;
pub const MARGIN_POSTER_MM: f32 = 10.0;
pub const MARGIN_ISO_DEFAULT_MM: f32 = 20.0;
pub const MARGIN_BOOK_GUTTER_MM: f32 = 28.0;

pub const MARGIN_DETENTS_MM: [f32; 5] = [
    MARGIN_OFFSET_BLEED_MM,
    MARGIN_FLYER_SAFE_MM,
    MARGIN_POSTER_MM,
    MARGIN_ISO_DEFAULT_MM,
    MARGIN_BOOK_GUTTER_MM,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarginProfile {
    IsoWriting,
    OffsetBleed,
    FlyerSafe,
    PosterDisplay,
    BookGutter,
    Custom,
}

impl MarginProfile {
    pub fn default_mm(self) -> (f32, f32, f32, f32) {
        match self {
            MarginProfile::IsoWriting => (20.0, 20.0, 20.0, 20.0),
            MarginProfile::OffsetBleed => (3.0, 3.0, 3.0, 3.0),
            MarginProfile::FlyerSafe => (5.0, 5.0, 5.0, 5.0),
            MarginProfile::PosterDisplay => (10.0, 10.0, 10.0, 10.0),
            MarginProfile::BookGutter => (28.0, 20.0, 20.0, 20.0),
            MarginProfile::Custom => (20.0, 20.0, 20.0, 20.0),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MarginProfile::IsoWriting => "ISO 20mm",
            MarginProfile::OffsetBleed => "Bleed 3mm",
            MarginProfile::FlyerSafe => "Flyer 5mm",
            MarginProfile::PosterDisplay => "Poster 10mm",
            MarginProfile::BookGutter => "Gutter 28mm",
            MarginProfile::Custom => "Custom",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocFormat {
    Neutral,
    PdfA2b,
    Docx,
    Odt,
    Latex,
    Markdown,
    PlainText,
    VaultCodex,
}

impl DocFormat {
    pub fn extension(self) -> Option<&'static str> {
        match self {
            DocFormat::Neutral => None,
            DocFormat::PdfA2b => Some("pdf"),
            DocFormat::Docx => Some("docx"),
            DocFormat::Odt => Some("odt"),
            DocFormat::Latex => Some("tex"),
            DocFormat::Markdown => Some("md"),
            DocFormat::PlainText => Some("txt"),
            DocFormat::VaultCodex => Some("tscr"),
        }
    }
}

const MAX_UNDO_DEPTH: usize = 64;
const COALESCE_TIMEOUT_MS: u128 = 650;

#[derive(Clone)]
pub struct UndoSnapshot {
    pub buffer: AttributedBuffer,
    pub plates: Vec<EmbeddedPlate>,
    pub cursor_pos: usize,
    pub selection_anchor: Option<usize>,
}

pub struct UndoRing {
    undo_stack: Vec<UndoSnapshot>,
    redo_stack: Vec<UndoSnapshot>,
    last_checkpoint_time: Instant,
    has_active_keystroke_cluster: bool,
}

impl Default for UndoRing {
    fn default() -> Self {
        Self::new()
    }
}

impl UndoRing {
    pub fn new() -> Self {
        Self {
            undo_stack: Vec::with_capacity(MAX_UNDO_DEPTH),
            redo_stack: Vec::with_capacity(MAX_UNDO_DEPTH),
            last_checkpoint_time: Instant::now(),
            has_active_keystroke_cluster: false,
        }
    }

    #[inline(always)]
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    #[inline(always)]
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn push_checkpoint(
        &mut self,
        current_buf: &AttributedBuffer,
        current_plates: &[EmbeddedPlate],
        cursor_pos: usize,
        selection_anchor: Option<usize>,
    ) {
        if self.undo_stack.len() >= MAX_UNDO_DEPTH {
            self.undo_stack.remove(0);
        }

        self.undo_stack.push(UndoSnapshot {
            buffer: current_buf.clone(),
            plates: current_plates.to_vec(),
            cursor_pos,
            selection_anchor,
        });

        self.redo_stack.clear();
        self.has_active_keystroke_cluster = false;
        self.last_checkpoint_time = Instant::now();
    }

    pub fn record_keystroke(
        &mut self,
        current_before_char: &AttributedBuffer,
        current_plates: &[EmbeddedPlate],
        cursor_pos: usize,
        selection_anchor: Option<usize>,
        inserted_char: char,
    ) {
        let elapsed = self.last_checkpoint_time.elapsed().as_millis();
        let is_delimiter = inserted_char.is_whitespace() || inserted_char == '\n';

        if !self.has_active_keystroke_cluster || elapsed > COALESCE_TIMEOUT_MS || is_delimiter {
            self.push_checkpoint(
                current_before_char,
                current_plates,
                cursor_pos,
                selection_anchor,
            );
            if !is_delimiter {
                self.has_active_keystroke_cluster = true;
            }
        }

        self.last_checkpoint_time = Instant::now();
    }

    pub fn undo(
        &mut self,
        current_buf: &mut AttributedBuffer,
        current_plates: &mut Vec<EmbeddedPlate>,
        cursor_pos: &mut usize,
        selection_anchor: &mut Option<usize>,
    ) -> bool {
        let snapshot = match self.undo_stack.pop() {
            Some(s) => s,
            None => return false,
        };

        if self.redo_stack.len() >= MAX_UNDO_DEPTH {
            self.redo_stack.remove(0);
        }
        self.redo_stack.push(UndoSnapshot {
            buffer: current_buf.clone(),
            plates: current_plates.clone(),
            cursor_pos: *cursor_pos,
            selection_anchor: *selection_anchor,
        });

        *current_buf = snapshot.buffer;
        *current_plates = snapshot.plates;
        *cursor_pos = snapshot.cursor_pos;
        *selection_anchor = snapshot.selection_anchor;
        self.has_active_keystroke_cluster = false;

        true
    }

    pub fn redo(
        &mut self,
        current_buf: &mut AttributedBuffer,
        current_plates: &mut Vec<EmbeddedPlate>,
        cursor_pos: &mut usize,
        selection_anchor: &mut Option<usize>,
    ) -> bool {
        let snapshot = match self.redo_stack.pop() {
            Some(s) => s,
            None => return false,
        };

        if self.undo_stack.len() >= MAX_UNDO_DEPTH {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(UndoSnapshot {
            buffer: current_buf.clone(),
            plates: current_plates.clone(),
            cursor_pos: *cursor_pos,
            selection_anchor: *selection_anchor,
        });

        *current_buf = snapshot.buffer;
        *current_plates = snapshot.plates;
        *cursor_pos = snapshot.cursor_pos;
        *selection_anchor = snapshot.selection_anchor;
        self.has_active_keystroke_cluster = false;

        true
    }
}

pub struct DocumentTab {
    pub id: u64,
    pub title: String,
    pub format: DocFormat,
    pub file_path: Option<PathBuf>,
    pub vault_doc_id: Option<u64>,
    pub buffer: AttributedBuffer,
    pub plates: Vec<EmbeddedPlate>,
    pub cursor_pos: usize,
    pub selection_anchor: Option<usize>,
    pub undo_ring: UndoRing,
    pub margin_profile: MarginProfile,
    pub margin_left_mm: f32,
    pub margin_right_mm: f32,
    pub margin_top_mm: f32,
    pub margin_bottom_mm: f32,
    pub scroll_y: f32,
    pub is_dirty: bool,
    pub is_sealed: bool,
}

impl DocumentTab {
    pub fn new_neutral(id: u64, title: String) -> Self {
        let (ml, mr, mt, mb) = MarginProfile::IsoWriting.default_mm();

        Self {
            id,
            title,
            format: DocFormat::Neutral,
            file_path: None,
            vault_doc_id: None,
            buffer: AttributedBuffer::new(),
            plates: Vec::new(),
            cursor_pos: 0,
            selection_anchor: None,
            undo_ring: UndoRing::new(),
            margin_profile: MarginProfile::IsoWriting,
            margin_left_mm: ml,
            margin_right_mm: mr,
            margin_top_mm: mt,
            margin_bottom_mm: mb,
            scroll_y: 0.0,
            is_dirty: false,
            is_sealed: false,
        }
    }

    pub fn tab_display_title(&self) -> String {
        let ext = self.format.extension();
        let stem = match ext {
            Some(e) => {
                let suffix = format!(".{}", e);
                self.title.strip_suffix(&suffix).unwrap_or(&self.title)
            }
            None => &self.title,
        };

        let mut chars = stem.chars();
        let prefix: String = chars.by_ref().take(15).collect();
        let truncated_stem = if chars.nth(1).is_some() {
            format!("{}…", prefix)
        } else {
            stem.to_string()
        };

        match ext {
            Some(e) => format!("{}.{}", truncated_stem, e),
            None => truncated_stem,
        }
    }

    pub fn apply_margin_profile(&mut self, profile: MarginProfile) {
        self.margin_profile = profile;
        let (ml, mr, mt, mb) = profile.default_mm();
        self.margin_left_mm = ml;
        self.margin_right_mm = mr;
        self.margin_top_mm = mt;
        self.margin_bottom_mm = mb;
        self.is_dirty = true;
    }
}

pub const MAX_SESSION_TABS: usize = 16;

pub struct WorkspaceSession {
    pub tabs: Vec<DocumentTab>,
    pub active_tab_idx: usize,
    pub next_doc_id: u64,
    pub rich_clipboard: Option<AttributedBuffer>,
    pub plate_clipboard: Option<EmbeddedPlate>,
}

impl Default for WorkspaceSession {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkspaceSession {
    pub fn new() -> Self {
        let first_tab = DocumentTab::new_neutral(1, "Codex 1".to_string());

        Self {
            tabs: vec![first_tab],
            active_tab_idx: 0,
            next_doc_id: 2,
            rich_clipboard: None,
            plate_clipboard: None,
        }
    }

    #[inline(always)]
    pub fn active_tab(&self) -> &DocumentTab {
        &self.tabs[self.active_tab_idx]
    }

    #[inline(always)]
    pub fn active_tab_mut(&mut self) -> &mut DocumentTab {
        &mut self.tabs[self.active_tab_idx]
    }

    pub fn create_neutral_tab(&mut self) -> usize {
        if self.tabs.len() >= MAX_SESSION_TABS {
            return self.active_tab_idx;
        }

        let title = format!("Codex {}", self.next_doc_id);
        let tab = DocumentTab::new_neutral(self.next_doc_id, title);
        self.next_doc_id += 1;

        self.tabs.push(tab);
        self.active_tab_idx = self.tabs.len() - 1;
        self.active_tab_idx
    }

    pub fn close_tab(&mut self, idx: usize) -> bool {
        if self.tabs.len() <= 1 || idx >= self.tabs.len() {
            return false;
        }

        self.tabs.remove(idx);
        if self.active_tab_idx >= self.tabs.len() {
            self.active_tab_idx = self.tabs.len().saturating_sub(1);
        }
        true
    }

    pub fn select_tab(&mut self, idx: usize) {
        if idx < self.tabs.len() {
            self.active_tab_idx = idx;
        }
    }

    pub fn has_dirty_tabs(&self) -> bool {
        self.tabs.iter().any(|t| t.is_dirty)
    }

    pub fn first_dirty_tab_idx(&self) -> Option<usize> {
        self.tabs.iter().position(|t| t.is_dirty)
    }

    pub fn snap_margin_mm(raw_mm: f32, snap_range_mm: f32) -> f32 {
        let mut best_mm = raw_mm.max(MARGIN_OFFSET_BLEED_MM);
        let mut min_diff = snap_range_mm;

        for &detent in &MARGIN_DETENTS_MM {
            let diff = (raw_mm - detent).abs();
            if diff <= min_diff {
                min_diff = diff;
                best_mm = detent;
            }
        }

        best_mm
    }
}
//! THE SCRIBE // NODE 05: SCRIPTORIUM ENGINE & SEAMLESS OVERTURE
//! Centennial Standard 2098 | ENMEICORP Doneware Invariance

pub mod chrome;
pub mod clipboard;
pub mod desk;
pub mod modals;
pub mod raster;
pub mod richtext;
pub mod session;

use crate::nodes::codec::{self, DecodedDocument};
use crate::nodes::splash::{CANVAS_COLOR, SplashAssets, SplashState};
use crate::nodes::vault::citadel::{CitadelSentinel, MemorySanctum, SecretKeyGuard, fill_csprng};
use crate::nodes::vault::{CodexDocument, CodexVault, DocumentFormat, VaultCrypto};
use modals::{ActiveModal, ExitGuardTarget, ModalButtonAction, PassphraseMode};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

pub use chrome::{
    CRT_SHUTDOWN_DURATION_SECS, ChromeAction, ChromePalette, EnmeiShutdown, ShutdownPhase,
    WindowChrome,
};
pub use desk::{
    A4_HEIGHT_MM, A4_WIDTH_MM, ActiveDropdown, CitadelTarget, CommandAction, CyanGuide, DeskEngine,
    DeskPalette, DragTarget, ExportTarget, FOUNDRY_NAMES, GuiLocale, INKS_DAY, INKS_NIGHT,
    MathSymbol, PaperGeometry, PlateauDesk, PlateauPalette, RulerPalette, TextAlign,
};
pub use raster::*;
pub use richtext::{
    AttributedBuffer, EmbeddedPlate, FontFamily, FontSet, Foundry, GlyphCache, ImageWrapMode,
    RichTextEngine, TextRun,
};
pub use session::{
    DocFormat, DocumentTab, MARGIN_DETENTS_MM, MARGIN_FLYER_SAFE_MM, MARGIN_ISO_DEFAULT_MM,
    MARGIN_OFFSET_BLEED_MM, MARGIN_POSTER_MM, MAX_SESSION_TABS, MarginProfile, UndoRing,
    WorkspaceSession,
};

pub struct BrownNoiseSource {
    #[allow(dead_code)]
    sample_rate: u32,
    last_val_l: f32,
    last_val_r: f32,
    rng_state: u64,
    toggle_channel: bool,
}

impl BrownNoiseSource {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            last_val_l: 0.0,
            last_val_r: 0.0,
            rng_state: 0x9E3779B97F4A7C15,
            toggle_channel: false,
        }
    }

    #[inline(always)]
    fn next_white_noise(&mut self) -> f32 {
        self.rng_state ^= self.rng_state << 13;
        self.rng_state ^= self.rng_state >> 7;
        self.rng_state ^= self.rng_state << 17;
        let norm = (self.rng_state as f64) / (u64::MAX as f64);
        ((norm * 2.0) - 1.0) as f32
    }
}

impl Iterator for BrownNoiseSource {
    type Item = f32;

    #[inline(always)]
    fn next(&mut self) -> Option<f32> {
        self.toggle_channel = !self.toggle_channel;
        const ATTENUATION: f32 = 0.068;
        const LEAK: f32 = 0.992;
        const INPUT_GAIN: f32 = 0.010;

        if self.toggle_channel {
            let white = self.next_white_noise();
            self.last_val_l = LEAK * self.last_val_l + INPUT_GAIN * white;
            Some(self.last_val_l * ATTENUATION)
        } else {
            let white = self.next_white_noise();
            self.last_val_r = LEAK * self.last_val_r + INPUT_GAIN * white;
            Some(self.last_val_r * ATTENUATION)
        }
    }
}

#[cfg(windows)]
mod platform_audio {
    use super::*;
    use rodio::{OutputStream, OutputStreamHandle, Sink, Source};
    use std::time::Duration;

    impl Source for BrownNoiseSource {
        #[inline(always)]
        fn current_frame_len(&self) -> Option<usize> {
            None
        }
        #[inline(always)]
        fn channels(&self) -> u16 {
            2
        }
        #[inline(always)]
        fn sample_rate(&self) -> u32 {
            self.sample_rate
        }
        #[inline(always)]
        fn total_duration(&self) -> Option<Duration> {
            None
        }
    }

    pub struct BrownNoiseController {
        _stream: Option<OutputStream>,
        _stream_handle: Option<OutputStreamHandle>,
        sink: Option<Sink>,
        pub is_active: bool,
    }

    impl Default for BrownNoiseController {
        fn default() -> Self {
            Self::new()
        }
    }

    impl BrownNoiseController {
        pub fn new() -> Self {
            let (stream, stream_handle, sink) = match OutputStream::try_default() {
                Ok((s, sh)) => {
                    let snk = Sink::try_new(&sh).ok();
                    if let Some(ref snk) = snk {
                        snk.pause();
                        snk.append(BrownNoiseSource::new(48000));
                    }
                    (Some(s), Some(sh), snk)
                }
                Err(_) => (None, None, None),
            };

            Self {
                _stream: stream,
                _stream_handle: stream_handle,
                sink,
                is_active: false,
            }
        }

        pub fn toggle(&mut self) -> bool {
            self.set_active(!self.is_active);
            self.is_active
        }

        pub fn set_active(&mut self, active: bool) {
            self.is_active = active;
            if let Some(ref snk) = self.sink {
                if active {
                    snk.play();
                } else {
                    snk.pause();
                }
            }
        }

        pub fn set_volume(&mut self, vol: f32) {
            if let Some(ref snk) = self.sink {
                snk.set_volume(vol.clamp(0.0, 1.0));
            }
        }
    }
}

#[cfg(not(windows))]
mod platform_audio {
    pub struct BrownNoiseController {
        pub is_active: bool,
    }
    impl Default for BrownNoiseController {
        fn default() -> Self {
            Self::new()
        }
    }
    impl BrownNoiseController {
        pub fn new() -> Self {
            Self { is_active: false }
        }
        pub fn toggle(&mut self) -> bool {
            self.is_active = !self.is_active;
            self.is_active
        }
        pub fn set_active(&mut self, active: bool) {
            self.is_active = active;
        }
        pub fn set_volume(&mut self, _vol: f32) {}
    }
}

pub use platform_audio::BrownNoiseController;

pub fn fast_separable_box_blur(src: &[u32], w: usize, h: usize, radius: usize) -> Vec<u32> {
    if w == 0 || h == 0 || src.len() < w * h {
        return Vec::new();
    }
    let mut temp = vec![0u32; w * h];
    let mut dst = vec![0u32; w * h];
    let r = radius.max(1);
    let div = (2 * r + 1) as u32;

    for y in 0..h {
        let row = y * w;
        let mut acc_r = 0u32;
        let mut acc_g = 0u32;
        let mut acc_b = 0u32;

        let first = src[row];
        acc_r += ((first >> 16) & 0xFF) * (r + 1) as u32;
        acc_g += ((first >> 8) & 0xFF) * (r + 1) as u32;
        acc_b += (first & 0xFF) * (r + 1) as u32;

        for x in 1..=r {
            let p = src[row + x.min(w - 1)];
            acc_r += (p >> 16) & 0xFF;
            acc_g += (p >> 8) & 0xFF;
            acc_b += p & 0xFF;
        }

        for x in 0..w {
            temp[row + x] = (((acc_r / div) & 0xFF) << 16)
                | (((acc_g / div) & 0xFF) << 8)
                | ((acc_b / div) & 0xFF);
            let add_p = src[row + (x + r + 1).min(w - 1)];
            let sub_p = src[row + x.saturating_sub(r)];
            acc_r = acc_r + ((add_p >> 16) & 0xFF) - ((sub_p >> 16) & 0xFF);
            acc_g = acc_g + ((add_p >> 8) & 0xFF) - ((sub_p >> 8) & 0xFF);
            acc_b = acc_b + (add_p & 0xFF) - (sub_p & 0xFF);
        }
    }

    for x in 0..w {
        let mut acc_r = 0u32;
        let mut acc_g = 0u32;
        let mut acc_b = 0u32;

        let first = temp[x];
        acc_r += ((first >> 16) & 0xFF) * (r + 1) as u32;
        acc_g += ((first >> 8) & 0xFF) * (r + 1) as u32;
        acc_b += (first & 0xFF) * (r + 1) as u32;

        for y in 1..=r {
            let p = temp[y.min(h - 1) * w + x];
            acc_r += (p >> 16) & 0xFF;
            acc_g += (p >> 8) & 0xFF;
            acc_b += p & 0xFF;
        }

        for y in 0..h {
            dst[y * w + x] = (((acc_r / div) & 0xFF) << 16)
                | (((acc_g / div) & 0xFF) << 8)
                | ((acc_b / div) & 0xFF);
            let add_p = temp[(y + r + 1).min(h - 1) * w + x];
            let sub_p = temp[y.saturating_sub(r) * w + x];
            acc_r = acc_r + ((add_p >> 16) & 0xFF) - ((sub_p >> 16) & 0xFF);
            acc_g = acc_g + ((add_p >> 8) & 0xFF) - ((sub_p >> 8) & 0xFF);
            acc_b = acc_b + (add_p & 0xFF) - (sub_p & 0xFF);
        }
    }
    dst
}

#[inline]
fn decode_rgba_to_swar(bytes: &[u8], err_msg: &str) -> (Vec<u32>, usize, usize) {
    let img = image::load_from_memory(bytes).expect(err_msg).to_rgba8();
    let (w, h) = (img.width() as usize, img.height() as usize);
    let pixels = img
        .pixels()
        .map(|p| {
            ((p[3] as u32) << 24) | ((p[0] as u32) << 16) | ((p[1] as u32) << 8) | (p[2] as u32)
        })
        .collect();
    (pixels, w, h)
}

pub struct EditorAssets {
    pub bg_day_pixels: Vec<u32>,
    pub bg_blurred_pixels: Option<Vec<u32>>,
    pub bg_night_pixels: Vec<u32>,
    pub bg_w: usize,
    pub bg_h: usize,

    pub enmei_pixels: Vec<u32>,
    pub enmei_w: usize,
    pub enmei_h: usize,

    pub logo_pixels: Vec<u32>,
    pub logo_w: usize,
    pub logo_h: usize,

    pub foundry: Foundry,
    pub splash_assets: Option<SplashAssets>,
}

impl EditorAssets {
    pub fn load() -> Self {
        const BG_DAY_BYTES: &[u8] = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/TSEditorBG.png"
        ));
        let (bg_day_pixels, bg_w, bg_h) =
            decode_rgba_to_swar(BG_DAY_BYTES, "Missing TSEditorBG.png");
        let bg_blurred_pixels = Some(fast_separable_box_blur(&bg_day_pixels, bg_w, bg_h, 14));

        const BG_NIGHT_BYTES: &[u8] = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/TSEditorBGN.png"
        ));
        let (bg_night_pixels, _, _) =
            decode_rgba_to_swar(BG_NIGHT_BYTES, "Missing TSEditorBGN.png");

        const ENMEI_BYTES: &[u8] =
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/enmei.png"));
        let (enmei_pixels, enmei_w, enmei_h) =
            decode_rgba_to_swar(ENMEI_BYTES, "Missing enmei.png");

        const LOGO_BYTES: &[u8] =
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/enmeilogo.png"));
        let (logo_pixels, logo_w, logo_h) =
            decode_rgba_to_swar(LOGO_BYTES, "Missing enmeilogo.png");

        let foundry = Foundry::load();
        let splash_assets = Some(SplashAssets::load());

        Self {
            bg_day_pixels,
            bg_blurred_pixels,
            bg_night_pixels,
            bg_w,
            bg_h,
            enmei_pixels,
            enmei_w,
            enmei_h,
            logo_pixels,
            logo_w,
            logo_h,
            foundry,
            splash_assets,
        }
    }

    #[inline]
    pub fn release_splash_blur(&mut self) {
        self.bg_blurred_pixels = None;
        self.splash_assets = None;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorAction {
    None,
    MinimizeWindow,
    RequestShutdown,
    QuitApplication,
    OpenCitadelVault,
    OpenFilePicker,
    OpenImagePlatePicker,
    SealCitadelVault,
    ExportDocument(DocFormat),
    SaveActiveTab,
    GuardSaveTab(usize),
}

pub struct SessionVaultKey {
    sanctum: MemorySanctum,
    masked: [u8; 128],
    len: usize,
    cached_salt: [u8; 16],
    cached_key_masked: [u8; 32],
    has_cached_key: bool,
    pub is_unlocked: bool,
}

impl Default for SessionVaultKey {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionVaultKey {
    pub fn new() -> Self {
        let s = Self {
            sanctum: MemorySanctum::new(),
            masked: [0u8; 128],
            len: 0,
            cached_salt: [0u8; 16],
            cached_key_masked: [0u8; 32],
            has_cached_key: false,
            is_unlocked: false,
        };
        let _ = CitadelSentinel::lock_memory_page(s.masked.as_ptr(), s.masked.len());
        let _ = CitadelSentinel::lock_memory_page(
            s.cached_key_masked.as_ptr(),
            s.cached_key_masked.len(),
        );
        s
    }

    pub fn set(&mut self, pass_bytes: &[u8]) {
        if !self.matches_pass(pass_bytes) {
            MemorySanctum::purge(&mut self.cached_key_masked);
            self.cached_salt = [0u8; 16];
            self.has_cached_key = false;
        }
        MemorySanctum::purge(&mut self.masked);
        let n = pass_bytes.len().min(self.masked.len());
        self.masked[..n].copy_from_slice(&pass_bytes[..n]);
        self.sanctum.mask(&mut self.masked[..n]);
        self.len = n;
        self.is_unlocked = true;
    }

    pub fn matches_pass(&self, pass_bytes: &[u8]) -> bool {
        if !self.is_unlocked || self.len != pass_bytes.len() {
            return false;
        }
        let mut tmp = [0u8; 128];
        tmp[..self.len].copy_from_slice(&self.masked[..self.len]);
        self.sanctum.unmask(&mut tmp[..self.len]);
        let eq = tmp[..self.len] == *pass_bytes;
        MemorySanctum::purge(&mut tmp);
        eq
    }

    pub fn cache_key(&mut self, salt: [u8; 16], key: &SecretKeyGuard) {
        self.cached_salt = salt;
        self.cached_key_masked.copy_from_slice(key.as_bytes());
        self.sanctum.mask(&mut self.cached_key_masked);
        self.has_cached_key = true;
    }

    pub fn get_or_derive_key(&mut self, salt: &[u8; 16]) -> Result<SecretKeyGuard, String> {
        if !self.is_unlocked {
            return Err("Vault session locked".to_string());
        }
        if self.has_cached_key && self.cached_salt == *salt {
            let mut raw = self.cached_key_masked;
            self.sanctum.unmask(&mut raw);
            let guard = SecretKeyGuard::new(raw);
            MemorySanctum::purge(&mut raw);
            return Ok(guard);
        }
        let guard = self
            .with_pass(|pass| VaultCrypto::derive_key(pass.as_bytes(), salt))
            .ok_or_else(|| "Vault session locked".to_string())?
            .map_err(|_| "Argon2id key derivation failed".to_string())?;
        self.cache_key(*salt, &guard);
        Ok(guard)
    }

    pub fn copy_pass_masked_for_worker(&self) -> Option<(Vec<u8>, MemorySanctum)> {
        if !self.is_unlocked {
            return None;
        }
        let mut tmp = vec![0u8; self.len];
        tmp.copy_from_slice(&self.masked[..self.len]);
        self.sanctum.unmask(&mut tmp);
        let worker_sanctum = MemorySanctum::new();
        worker_sanctum.mask(&mut tmp);
        Some((tmp, worker_sanctum))
    }

    pub fn with_pass<R>(&self, f: impl FnOnce(&str) -> R) -> Option<R> {
        if !self.is_unlocked {
            return None;
        }
        let mut tmp = [0u8; 128];
        tmp[..self.len].copy_from_slice(&self.masked[..self.len]);
        self.sanctum.unmask(&mut tmp[..self.len]);
        let res = std::str::from_utf8(&tmp[..self.len]).ok().map(f);
        MemorySanctum::purge(&mut tmp);
        res
    }

    pub fn clear(&mut self) {
        MemorySanctum::purge(&mut self.masked);
        MemorySanctum::purge(&mut self.cached_key_masked);
        self.cached_salt = [0u8; 16];
        self.has_cached_key = false;
        self.len = 0;
        self.is_unlocked = false;
    }
}

impl Drop for SessionVaultKey {
    fn drop(&mut self) {
        self.clear();
    }
}

enum VaultJobOutcome {
    Sealed {
        tab_id: u64,
        doc_id: u64,
        salt: [u8; 16],
        key: SecretKeyGuard,
    },
    Deleted {
        doc_id: u64,
    },
}

struct VaultSealJob {
    rx: mpsc::Receiver<Result<VaultJobOutcome, String>>,
    label: String,
}

pub struct EditorState {
    pub assets: EditorAssets,
    pub splash: SplashState,
    pub noise_ctrl: BrownNoiseController,
    pub is_dark_mode: bool,
    pub is_selecting_text: bool,

    pub session: WorkspaceSession,
    pub chrome: WindowChrome,
    pub desk: DeskEngine,
    pub richtext: RichTextEngine,
    pub shutdown: EnmeiShutdown,
    pub active_modal: ActiveModal,
    pub vault_session: SessionVaultKey,
    vault_job: Option<VaultSealJob>,
    status_toast: Option<(String, bool, Instant)>,

    cached_bg: Vec<u32>,
    cached_bg_key: Option<(usize, usize, bool)>,
    cached_words_count: usize,
    cached_chars_count: usize,
    counts_stale: bool,

    pub last_frame_time: Instant,
    pub last_cursor_pos: usize,
    pub next_plate_id: u64,
    pub fb_w: usize,
    pub fb_h: usize,
}

impl Default for EditorState {
    fn default() -> Self {
        Self::new()
    }
}

impl EditorState {
    pub fn new() -> Self {
        let assets = EditorAssets::load();
        let splash = SplashState::new();
        let noise_ctrl = BrownNoiseController::new();
        let session = WorkspaceSession::new();

        Self {
            assets,
            splash,
            noise_ctrl,
            is_dark_mode: false,
            is_selecting_text: false,
            session,
            chrome: WindowChrome::new(),
            desk: DeskEngine::new(),
            richtext: RichTextEngine::new(),
            shutdown: EnmeiShutdown::new(CRT_SHUTDOWN_DURATION_SECS),
            active_modal: ActiveModal::None,
            vault_session: SessionVaultKey::new(),
            vault_job: None,
            status_toast: None,
            cached_bg: Vec::new(),
            cached_bg_key: None,
            cached_words_count: 0,
            cached_chars_count: 0,
            counts_stale: true,
            last_frame_time: Instant::now(),
            last_cursor_pos: 0,
            next_plate_id: 1,
            fb_w: 1280,
            fb_h: 800,
        }
    }

    pub fn set_status_toast(&mut self, msg: impl Into<String>, is_error: bool, secs: u64) {
        self.status_toast = Some((msg.into(), is_error, Instant::now() + Duration::from_secs(secs)));
    }

    fn poll_vault_job(&mut self) {
        let Some(ref job) = self.vault_job else { return };
        match job.rx.try_recv() {
            Ok(Ok(outcome)) => {
                self.vault_job = None;
                match outcome {
                    VaultJobOutcome::Sealed {
                        tab_id,
                        doc_id,
                        salt,
                        key,
                    } => {
                        self.vault_session.cache_key(salt, &key);
                        if let Some(tab) = self.session.tabs.iter_mut().find(|t| t.id == tab_id) {
                            tab.vault_doc_id = Some(doc_id);
                            tab.is_sealed = true;
                            tab.is_dirty = false;
                        }
                        self.set_status_toast(format!("Sealed codex #{doc_id} to Citadel."), false, 4);
                    }
                    VaultJobOutcome::Deleted { doc_id } => {
                        let msg = format!("Erased codex #{doc_id} from Citadel.");
                        self.set_status_toast(msg.clone(), false, 4);
                        if matches!(self.active_modal, ActiveModal::CitadelCatalog { .. }) {
                            self.open_citadel_catalog(Some(msg));
                        }
                    }
                }
            }
            Ok(Err(err)) => {
                self.vault_job = None;
                self.set_status_toast(err, true, 6);
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => {
                self.vault_job = None;
                self.set_status_toast("Citadel worker terminated unexpectedly.", true, 6);
            }
        }
    }

    pub fn finish_splash(&mut self) {
        if !self.splash.is_finished {
            self.splash.is_finished = true;
            self.assets.release_splash_blur();
            self.open_session_unlock_modal();
        }
    }

    pub fn request_shutdown(&mut self) {
        if self.vault_job.is_some() {
            self.set_status_toast("Wait: Citadel seal in progress before exiting.", true, 4);
            return;
        }
        self.sync_richtext_to_tab(false);
        if let Some(dirty_idx) = self.session.first_dirty_tab_idx() {
            let title = self.session.tabs[dirty_idx].title.clone();
            self.active_modal.purge_secrets();
            self.active_modal = ActiveModal::UnsavedExitGuard {
                target: ExitGuardTarget::QuitApp,
                dirty_tab_idx: dirty_idx,
                tab_title: title,
            };
            return;
        }
        self.vault_session.clear();
        self.active_modal.purge_secrets();
        self.active_modal = ActiveModal::None;
        self.shutdown.trigger();
    }

    pub fn request_close_tab(&mut self, idx: usize) {
        if self.session.tabs.len() <= 1 || idx >= self.session.tabs.len() {
            return;
        }
        self.sync_richtext_to_tab(false);
        if self.session.tabs[idx].is_dirty {
            let title = self.session.tabs[idx].title.clone();
            self.active_modal.purge_secrets();
            self.active_modal = ActiveModal::UnsavedExitGuard {
                target: ExitGuardTarget::CloseTab(idx),
                dirty_tab_idx: idx,
                tab_title: title,
            };
            return;
        }
        if self.session.close_tab(idx) {
            self.load_tab_to_richtext();
        }
    }

    pub fn continue_exit_guard(&mut self) {
        let modal = std::mem::replace(&mut self.active_modal, ActiveModal::None);
        if let ActiveModal::UnsavedExitGuard { target, .. } = modal {
            match target {
                ExitGuardTarget::CloseTab(idx) => {
                    if self.session.close_tab(idx) {
                        self.load_tab_to_richtext();
                    }
                }
                ExitGuardTarget::QuitApp => {
                    self.request_shutdown();
                }
            }
        }
    }

    pub fn open_decoded_document(&mut self, mut doc: DecodedDocument, path: Option<PathBuf>) {
        doc.normalize();
        self.sync_richtext_to_tab(false);

        let cur = self.session.active_tab();
        let reuse_active = cur.format == DocFormat::Neutral
            && !cur.is_dirty
            && cur.buffer.text.is_empty()
            && cur.plates.is_empty();

        if !reuse_active {
            self.session.create_neutral_tab();
        }

        let tab = self.session.active_tab_mut();
        tab.title = doc.title;
        tab.format = doc.format;
        tab.file_path = path;
        tab.vault_doc_id = None;
        tab.buffer = doc.buffer;
        tab.plates = doc.plates;
        tab.margin_profile = doc.margin_profile;
        tab.margin_left_mm = doc.margins_mm.0;
        tab.margin_right_mm = doc.margins_mm.1;
        tab.margin_top_mm = doc.margins_mm.2;
        tab.margin_bottom_mm = doc.margins_mm.3;
        tab.cursor_pos = 0;
        tab.selection_anchor = None;
        tab.scroll_y = 0.0;
        tab.is_dirty = false;
        tab.is_sealed = false;

        self.load_tab_to_richtext();
    }

    pub fn export_tab_to_path(
        &mut self,
        tab_idx: usize,
        path: &Path,
        fmt: DocFormat,
    ) -> Result<(), String> {
        self.sync_richtext_to_tab(false);
        if tab_idx >= self.session.tabs.len() {
            return Err("Invalid tab".to_string());
        }
        let doc = DecodedDocument::from_tab_with_paper_w(
            &self.session.tabs[tab_idx],
            self.desk.paper.w as f32,
        );
        codec::export_to_path(&doc, fmt, path, &self.assets.foundry)
            .map_err(|e| format!("{e}"))?;

        let tab = &mut self.session.tabs[tab_idx];
        tab.format = fmt;
        tab.file_path = Some(path.to_path_buf());
        if let Some(fname) = path.file_name().and_then(|s| s.to_str()) {
            tab.title = fname.to_string();
        }
        tab.is_dirty = false;
        Ok(())
    }

    pub fn open_session_unlock_modal(&mut self) {
        let Ok(exe) = std::env::current_exe() else { return };
        let Ok(vault) = CodexVault::mount_from_exe(&exe) else { return };
        let count = vault.query_catalog(None).map(|r| r.len()).unwrap_or(0);
        let title = if count == 0 {
            "New Citadel Vault (Set Session Master Pass Key)".to_string()
        } else {
            format!("In-EXE Vault ({count} encrypted codexes)")
        };
        self.active_modal = ActiveModal::new_passphrase(
            PassphraseMode::SessionUnlock,
            title,
            vault.total_sectors,
            None,
        );
    }

    pub fn open_citadel_catalog(&mut self, status_msg: Option<String>) {
        if self.vault_job.is_some() {
            self.set_status_toast("Citadel busy: sealing in progress.", true, 3);
            return;
        }
        if !self.vault_session.is_unlocked {
            self.open_session_unlock_modal();
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            self.set_status_toast("Cannot resolve executable path.", true, 4);
            return;
        };
        let Ok(vault) = CodexVault::mount_from_exe(&exe) else {
            self.set_status_toast("Failed to mount Citadel vault.", true, 4);
            return;
        };
        let rows = vault.query_catalog(None).unwrap_or_default();
        self.active_modal = ActiveModal::new_citadel_catalog(rows, vault.total_sectors, status_msg);
    }

    pub fn trigger_seal_active_tab(&mut self) {
        if self.vault_job.is_some() {
            self.set_status_toast("Citadel busy: sealing already in progress.", true, 3);
            return;
        }
        self.sync_richtext_to_tab(false);
        if !self.vault_session.is_unlocked {
            let title = self.session.active_tab().title.clone();
            let sectors = std::env::current_exe()
                .ok()
                .and_then(|p| CodexVault::mount_from_exe(&p).ok())
                .map(|v| v.total_sectors)
                .unwrap_or(0);
            self.active_modal = ActiveModal::new_passphrase(
                PassphraseMode::SealActiveTab,
                title,
                sectors,
                None,
            );
            return;
        }
        if let Err(err) = self.spawn_seal_active_tab_job() {
            self.set_status_toast(err, true, 5);
        }
    }

    fn spawn_seal_active_tab_job(&mut self) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|_| "Cannot resolve executable path".to_string())?;
        let mut vault =
            CodexVault::mount_from_exe(&exe).map_err(|_| "Failed to mount Citadel".to_string())?;
        let tab = self.session.active_tab();
        let tab_id = tab.id;
        let dec = DecodedDocument::from_tab(tab);
        let tscr_bytes = codec::encode_tscr(&dec).map_err(|e| format!("{e}"))?;

        let existing_max = vault
            .query_catalog(None)
            .unwrap_or_default()
            .into_iter()
            .map(|r| r.id)
            .max()
            .unwrap_or(0);
        let doc_id = tab.vault_doc_id.unwrap_or(existing_max + 1);
        let v_fmt = doc_format_to_vault(tab.format);

        let mut cdoc = CodexDocument::new(doc_id, v_fmt, tab.title.clone(), tscr_bytes);
        cdoc.is_encrypted = true;
        vault
            .stage_document(cdoc)
            .map_err(|_| "Failed to stage codex".to_string())?;

        let (mut masked_pass, sanctum) = self
            .vault_session
            .copy_pass_masked_for_worker()
            .ok_or_else(|| "Vault session locked".to_string())?;

        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let res = (|| -> Result<VaultJobOutcome, String> {
                let mut new_salt = [0u8; 16];
                fill_csprng(&mut new_salt).map_err(|_| "CSPRNG failure".to_string())?;
                sanctum.unmask(&mut masked_pass);
                let derive_res = VaultCrypto::derive_key(&masked_pass, &new_salt);
                MemorySanctum::purge(&mut masked_pass);
                let key = derive_res.map_err(|_| "Key derivation failed".to_string())?;

                vault
                    .seal_to_exe_with_key(&exe, new_salt, Some(&key))
                    .map_err(|_| "Seal failed (ensure EXE folder is writable)".to_string())?;
                Ok(VaultJobOutcome::Sealed {
                    tab_id,
                    doc_id,
                    salt: new_salt,
                    key,
                })
            })();
            MemorySanctum::purge(&mut masked_pass);
            let _ = tx.send(res);
        });

        self.vault_job = Some(VaultSealJob {
            rx,
            label: format!("Sealing codex #{doc_id} to Citadel..."),
        });
        Ok(())
    }

    fn summon_vault_doc_with_session_key(&mut self, doc_id: u64) -> Result<(), String> {
        if self.vault_job.is_some() {
            return Err("Citadel busy: sealing in progress.".to_string());
        }
        let exe = std::env::current_exe().map_err(|_| "Cannot resolve executable".to_string())?;
        let mut vault = CodexVault::mount_from_exe(&exe).map_err(|_| "Vault mount failed".to_string())?;
        let (is_enc, entry_salt) = vault
            .document_header_meta(doc_id)
            .map_err(|_| "Codex not found in Citadel".to_string())?;

        let key_guard = if is_enc {
            Some(self.vault_session.get_or_derive_key(&entry_salt)?)
        } else {
            None
        };

        let cdoc = vault
            .read_document_with_key(&exe, doc_id, key_guard.as_ref())
            .map_err(|_| "Decryption failed (Master Pass Key mismatch)".to_string())?;

        let mut decoded = codec::decode_tscr(&cdoc.body).map_err(|e| format!("{e}"))?;
        decoded.title = cdoc.title;
        decoded.format = vault_format_to_doc(cdoc.format);
        self.open_decoded_document(decoded, None);
        let tab = self.session.active_tab_mut();
        tab.vault_doc_id = Some(doc_id);
        tab.is_sealed = true;
        Ok(())
    }

    fn refresh_catalog_filter(&mut self) {
        self.active_modal.apply_catalog_filter();
    }

    pub fn handle_modal_enter(&mut self) -> EditorAction {
        match &self.active_modal {
            ActiveModal::CitadelCatalog {
                rows, selected_idx, ..
            } => {
                if let Some(idx) = *selected_idx {
                    if let Some(row) = rows.get(idx).cloned() {
                        match self.summon_vault_doc_with_session_key(row.id) {
                            Ok(()) => self.active_modal = ActiveModal::None,
                            Err(msg) => {
                                if let ActiveModal::CitadelCatalog { status_msg, .. } =
                                    &mut self.active_modal
                                {
                                    *status_msg = Some(msg);
                                }
                            }
                        }
                    }
                }
                EditorAction::None
            }
            ActiveModal::CitadelPassphrase { .. } => self.confirm_passphrase_modal(),
            _ => EditorAction::None,
        }
    }

    pub fn handle_modal_arrow(&mut self, delta: isize) {
        if let ActiveModal::CitadelCatalog {
            rows, selected_idx, ..
        } = &mut self.active_modal
        {
            if rows.is_empty() {
                *selected_idx = None;
                return;
            }
            let cur = selected_idx.unwrap_or(0) as isize;
            let max_i = (rows.len().min(10) - 1) as isize;
            *selected_idx = Some((cur + delta).clamp(0, max_i) as usize);
        }
    }

    fn confirm_passphrase_modal(&mut self) -> EditorAction {
        let (mode, target_title, total_sectors, mut pass_copy) = match &self.active_modal {
            ActiveModal::CitadelPassphrase {
                mode,
                target_title,
                buf,
                len,
                total_sectors,
                ..
            } => (
                *mode,
                target_title.clone(),
                *total_sectors,
                buf[..*len].to_vec(),
            ),
            _ => return EditorAction::None,
        };

        if pass_copy.is_empty() {
            MemorySanctum::purge(&mut pass_copy);
            if let ActiveModal::CitadelPassphrase { error_msg, .. } = &mut self.active_modal {
                *error_msg = Some("Master Pass Key cannot be empty.".to_string());
            }
            return EditorAction::None;
        }
        let Ok(pass_str) = std::str::from_utf8(&pass_copy) else {
            MemorySanctum::purge(&mut pass_copy);
            return EditorAction::None;
        };

        let Ok(exe) = std::env::current_exe() else {
            MemorySanctum::purge(&mut pass_copy);
            return EditorAction::None;
        };
        let Ok(mut vault) = CodexVault::mount_from_exe(&exe) else {
            MemorySanctum::purge(&mut pass_copy);
            return EditorAction::None;
        };

        let mut verified_pair: Option<([u8; 16], SecretKeyGuard)> = None;
        if !self.vault_session.matches_pass(&pass_copy) {
            let first_doc_id = vault
                .query_catalog(None)
                .ok()
                .and_then(|r| r.first().map(|x| x.id));
            if let Some(check_id) = first_doc_id {
                if let Ok((is_enc, salt)) = vault.document_header_meta(check_id) {
                    if is_enc {
                        let Ok(k) = VaultCrypto::derive_key(pass_str.as_bytes(), &salt) else {
                            MemorySanctum::purge(&mut pass_copy);
                            return EditorAction::None;
                        };
                        if vault
                            .read_document_with_key(&exe, check_id, Some(&k))
                            .is_err()
                        {
                            MemorySanctum::purge(&mut pass_copy);
                            self.active_modal = ActiveModal::new_passphrase(
                                mode,
                                target_title,
                                total_sectors,
                                Some("Invalid Master Pass Key.".to_string()),
                            );
                            return EditorAction::None;
                        }
                        verified_pair = Some((salt, k));
                    }
                }
            }
        }

        match mode {
            PassphraseMode::SessionUnlock => {
                self.vault_session.set(&pass_copy);
                if let Some((salt, k)) = verified_pair {
                    self.vault_session.cache_key(salt, &k);
                }
                MemorySanctum::purge(&mut pass_copy);
                self.active_modal.purge_secrets();
                self.active_modal = ActiveModal::None;
            }
            PassphraseMode::SealActiveTab => {
                self.vault_session.set(&pass_copy);
                if let Some((salt, k)) = verified_pair {
                    self.vault_session.cache_key(salt, &k);
                }
                MemorySanctum::purge(&mut pass_copy);
                self.active_modal.purge_secrets();
                self.active_modal = ActiveModal::None;
                if let Err(err) = self.spawn_seal_active_tab_job() {
                    self.set_status_toast(err, true, 5);
                }
            }
            PassphraseMode::DeleteEntry { doc_id } => {
                MemorySanctum::purge(&mut pass_copy);
                self.active_modal.purge_secrets();
                self.active_modal = ActiveModal::None;

                if let Err(e) = vault.remove_document(doc_id) {
                    self.set_status_toast(format!("Delete failed: {e:?}"), true, 5);
                    return EditorAction::None;
                }

                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let res = vault
                        .seal_to_exe(&exe, None)
                        .map(|()| VaultJobOutcome::Deleted { doc_id })
                        .map_err(|_| "Failed to commit delete (EXE folder writable?)".to_string());
                    let _ = tx.send(res);
                });

                self.vault_job = Some(VaultSealJob {
                    rx,
                    label: format!("Erasing codex #{doc_id} from Citadel..."),
                });
            }
        }

        EditorAction::None
    }

    pub fn toggle_theme(&mut self) {
        self.is_dark_mode = !self.is_dark_mode;
    }

    pub fn toggle_noise(&mut self) {
        self.noise_ctrl.toggle();
    }

    #[inline]
    fn push_undo_checkpoint(&mut self) {
        let cur_buf = self.richtext.doc.clone();
        let cur_plates = self.richtext.plates.clone();
        let cur_pos = self.richtext.cursor_pos;
        let cur_sel = self.richtext.selection_anchor;
        self.session.active_tab_mut().undo_ring.push_checkpoint(
            &cur_buf,
            &cur_plates,
            cur_pos,
            cur_sel,
        );
    }

    pub fn sync_richtext_to_tab(&mut self, mark_dirty: bool) {
        let tab = self.session.active_tab_mut();
        tab.buffer = self.richtext.doc.clone();
        tab.plates = self.richtext.plates.clone();
        tab.cursor_pos = self.richtext.cursor_pos;
        tab.selection_anchor = self.richtext.selection_anchor;
        tab.scroll_y = self.desk.scroll_y;
        tab.margin_profile = self.desk.active_margin_profile;
        tab.margin_left_mm = self.desk.margin_left_mm;
        tab.margin_right_mm = self.desk.margin_right_mm;
        tab.margin_top_mm = self.desk.margin_top_mm;
        tab.margin_bottom_mm = self.desk.margin_bottom_mm;
        if mark_dirty {
            tab.is_dirty = true;
        }
    }

    pub fn load_tab_to_richtext(&mut self) {
        let tab = self.session.active_tab();
        self.richtext.doc = tab.buffer.clone();
        self.richtext.plates = tab.plates.clone();
        self.richtext.cursor_pos = tab.cursor_pos;
        self.richtext.selection_anchor = tab.selection_anchor;
        self.desk.scroll_y = tab.scroll_y;
        self.desk.active_margin_profile = tab.margin_profile;
        self.desk.margin_left_mm = tab.margin_left_mm;
        self.desk.margin_right_mm = tab.margin_right_mm;
        self.desk.margin_top_mm = tab.margin_top_mm;
        self.desk.margin_bottom_mm = tab.margin_bottom_mm;
        self.desk.apply_margins_from_mm();
        self.richtext.is_dirty = true;
        self.counts_stale = true;
        self.sync_style_intent_from_caret(true);
    }

    pub fn sync_style_intent_from_caret(&mut self, force: bool) {
        if let Some(plate_align) = self.richtext.selected_plate_align() {
            self.desk.active_alignment = plate_align;
            return;
        }

        let pos = self.richtext.cursor_pos;
        if !force && pos == self.last_cursor_pos {
            return;
        }
        self.last_cursor_pos = pos;

        let mut matched_run: Option<&TextRun> = None;
        for run in &self.richtext.doc.runs {
            if (pos == 0 && run.start == 0 && run.end > 0)
                || (pos > 0 && pos > run.start && pos <= run.end)
            {
                matched_run = Some(run);
                break;
            }
        }
        if matched_run.is_none() {
            for run in &self.richtext.doc.runs {
                if pos >= run.start && pos <= run.end {
                    matched_run = Some(run);
                    break;
                }
            }
        }

        if let Some(run) = matched_run {
            self.desk.active_font_idx = font_family_to_idx(run.font_family);
            self.desk.font_size_pt = run.size_pt.round().clamp(8.0, 72.0) as u32;
            self.desk.is_bold_active = run.is_bold;
            self.desk.is_italic_active = run.is_italic;
            self.desk.active_ink = run.color;

            self.richtext.active_font = run.font_family;
            self.richtext.active_size = run.size_pt;
            self.richtext.active_bold = run.is_bold;
            self.richtext.active_italic = run.is_italic;
            self.richtext.active_color = run.color;
        } else {
            self.richtext.active_font = idx_to_font_family(self.desk.active_font_idx);
            self.richtext.active_size = self.desk.font_size_pt as f32;
            self.richtext.active_bold = self.desk.is_bold_active;
            self.richtext.active_italic = self.desk.is_italic_active;
            self.richtext.active_color = self.desk.active_ink;
        }

        self.desk.active_alignment = self.richtext.doc.alignment_at_offset(pos);
    }

    pub fn handle_undo(&mut self) {
        if self.active_modal.is_open() {
            return;
        }
        let tab = self.session.active_tab_mut();
        if tab.undo_ring.undo(
            &mut self.richtext.doc,
            &mut self.richtext.plates,
            &mut self.richtext.cursor_pos,
            &mut self.richtext.selection_anchor,
        ) {
            tab.is_dirty = true;
            self.richtext.is_dirty = true;
            self.counts_stale = true;
            self.sync_style_intent_from_caret(true);
            self.sync_richtext_to_tab(false);
        }
    }

    pub fn handle_redo(&mut self) {
        if self.active_modal.is_open() {
            return;
        }
        let tab = self.session.active_tab_mut();
        if tab.undo_ring.redo(
            &mut self.richtext.doc,
            &mut self.richtext.plates,
            &mut self.richtext.cursor_pos,
            &mut self.richtext.selection_anchor,
        ) {
            tab.is_dirty = true;
            self.richtext.is_dirty = true;
            self.counts_stale = true;
            self.sync_style_intent_from_caret(true);
            self.sync_richtext_to_tab(false);
        }
    }

    pub fn handle_toggle_bold(&mut self) {
        if !self.splash.is_finished || self.shutdown.is_active() || self.active_modal.is_open() {
            return;
        }
        let next_bold = !self.desk.is_bold_active;
        self.desk.is_bold_active = next_bold;
        self.richtext.active_bold = next_bold;
        if self.richtext.selection_bounds().is_some() {
            self.push_undo_checkpoint();
            self.richtext.apply_bold_to_selection(next_bold);
            self.sync_richtext_to_tab(true);
        }
    }

    pub fn handle_toggle_italic(&mut self) {
        if !self.splash.is_finished || self.shutdown.is_active() || self.active_modal.is_open() {
            return;
        }
        let next_italic = !self.desk.is_italic_active;
        self.desk.is_italic_active = next_italic;
        self.richtext.active_italic = next_italic;
        if self.richtext.selection_bounds().is_some() {
            self.push_undo_checkpoint();
            self.richtext.apply_italic_to_selection(next_italic);
            self.sync_richtext_to_tab(true);
        }
    }

    pub fn handle_select_all(&mut self) {
        if !self.splash.is_finished || self.shutdown.is_active() || self.active_modal.is_open() {
            return;
        }
        self.richtext.select_all();
        self.sync_style_intent_from_caret(true);
        self.sync_richtext_to_tab(false);
    }

    pub fn handle_copy(&mut self) -> Option<String> {
        if !self.splash.is_finished || self.shutdown.is_active() || self.active_modal.is_open() {
            return None;
        }
        if let Some((s, e)) = self.richtext.selection_bounds() {
            let slice = self.richtext.doc.extract_slice(s, e);
            let plain = slice.text.clone();
            self.session.rich_clipboard = Some(slice);
            return Some(plain);
        }
        if let Some(plate_id) = self.richtext.selected_plate_id {
            if let Some(plate) = self.richtext.plates.iter().find(|p| p.id == plate_id) {
                self.session.plate_clipboard = Some(plate.clone());
            }
        }
        None
    }

    pub fn handle_cut(&mut self) -> Option<String> {
        if !self.splash.is_finished || self.shutdown.is_active() || self.active_modal.is_open() {
            return None;
        }
        if let Some((s, e)) = self.richtext.selection_bounds() {
            let slice = self.richtext.doc.extract_slice(s, e);
            let plain = slice.text.clone();
            self.session.rich_clipboard = Some(slice);
            self.push_undo_checkpoint();
            self.richtext.delete_selection_range(s, e);
            self.counts_stale = true;
            self.sync_style_intent_from_caret(true);
            self.sync_richtext_to_tab(true);
            return Some(plain);
        }
        if let Some(plate_id) = self.richtext.selected_plate_id {
            if let Some(idx) = self.richtext.plates.iter().position(|p| p.id == plate_id) {
                self.session.plate_clipboard = Some(self.richtext.plates[idx].clone());
                self.push_undo_checkpoint();
                self.richtext.plates.remove(idx);
                self.richtext.selected_plate_id = None;
                self.richtext.resizing_handle = None;
                self.richtext.is_moving_plate = false;
                self.richtext.is_dirty = true;
                self.sync_richtext_to_tab(true);
            }
        }
        None
    }

    pub fn handle_paste(&mut self, os_text: Option<&str>) {
        if !self.splash.is_finished || self.shutdown.is_active() || self.active_modal.is_open() {
            return;
        }
        if let Some(text) = os_text {
            if !text.is_empty() {
                self.push_undo_checkpoint();
                if let Some((s, e)) = self.richtext.selection_bounds() {
                    self.richtext.delete_selection_range(s, e);
                }
                let matches_rich = self
                    .session
                    .rich_clipboard
                    .as_ref()
                    .is_some_and(|rc| rc.text == text);
                if matches_rich {
                    if let Some(rich) = self.session.rich_clipboard.clone() {
                        self.richtext.cursor_pos = self
                            .richtext
                            .doc
                            .insert_attributed_buffer(self.richtext.cursor_pos, &rich);
                        self.richtext.selection_anchor = None;
                        self.richtext.is_dirty = true;
                    }
                } else {
                    self.richtext.insert_str(text);
                }
                self.counts_stale = true;
                self.richtext.caret_timer = Instant::now();
                self.sync_style_intent_from_caret(true);
                self.sync_richtext_to_tab(true);
                return;
            }
        }

        if let Some(mut plate) = self.session.plate_clipboard.clone() {
            self.push_undo_checkpoint();
            plate.id = self.next_plate_id;
            self.next_plate_id += 1;
            plate.rel_x += 16.0;
            plate.rel_y += 16.0;
            self.richtext.selected_plate_id = Some(plate.id);
            self.richtext.plates.push(plate);
            self.richtext.is_dirty = true;
            self.sync_richtext_to_tab(true);
        }
    }

    pub fn handle_move_cursor(&mut self, delta: isize, extend_selection: bool) {
        if !self.splash.is_finished
            || self.shutdown.is_active()
            || delta == 0
            || self.active_modal.is_open()
        {
            return;
        }
        if extend_selection && self.richtext.selection_anchor.is_none() {
            self.richtext.selection_anchor = Some(self.richtext.cursor_pos);
        } else if !extend_selection {
            if let Some((s, e)) = self.richtext.selection_bounds() {
                self.richtext.cursor_pos = if delta < 0 { s } else { e };
                self.richtext.selection_anchor = None;
                self.richtext.caret_timer = Instant::now();
                self.sync_style_intent_from_caret(true);
                return;
            }
            self.richtext.selection_anchor = None;
        }

        let mut pos = self.richtext.cursor_pos;
        if delta < 0 {
            for _ in 0..delta.unsigned_abs() {
                pos = self.richtext.doc.prev_char_boundary(pos);
            }
        } else {
            for _ in 0..delta.unsigned_abs() {
                pos = self.richtext.doc.next_char_boundary(pos);
            }
        }
        self.richtext.cursor_pos = pos;
        self.richtext.caret_timer = Instant::now();
        self.sync_style_intent_from_caret(true);
    }

    pub fn handle_home_end(&mut self, to_end: bool, extend_selection: bool) {
        if !self.splash.is_finished || self.shutdown.is_active() || self.active_modal.is_open() {
            return;
        }
        if extend_selection && self.richtext.selection_anchor.is_none() {
            self.richtext.selection_anchor = Some(self.richtext.cursor_pos);
        } else if !extend_selection {
            self.richtext.selection_anchor = None;
        }

        self.richtext.cursor_pos = if to_end {
            self.richtext
                .doc
                .find_paragraph_end(self.richtext.cursor_pos)
        } else {
            self.richtext
                .doc
                .find_paragraph_start(self.richtext.cursor_pos)
        };
        self.richtext.caret_timer = Instant::now();
        self.sync_style_intent_from_caret(true);
    }

    pub fn import_image_plate(&mut self, path: &Path) -> Result<(), &'static str> {
        let meta = std::fs::metadata(path).map_err(|_| "Failed to query image file metadata")?;
        const MAX_IMAGE_BYTES: u64 = 5 * 1024 * 1024;
        if meta.len() >= MAX_IMAGE_BYTES {
            return Err("Image exceeds the strict 5 MiB archival ceiling");
        }

        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();

        if ext != "png" && ext != "jpg" && ext != "jpeg" {
            return Err("Unsupported format: strictly PNG and JPEG only");
        }

        let bytes = std::fs::read(path).map_err(|_| "Failed to read image bytes from disk")?;
        let dyn_img =
            image::load_from_memory(&bytes).map_err(|_| "Corrupted or invalid image data")?;
        let (raw_w, raw_h) = (dyn_img.width() as usize, dyn_img.height() as usize);

        if raw_w == 0 || raw_h == 0 || raw_w > 4096 || raw_h > 4096 {
            return Err("Image pixel dimensions exceed 4096px boundary");
        }

        let paper = &self.desk.paper;
        let content_w = (paper
            .w
            .saturating_sub(paper.margin_left + paper.margin_right) as f32)
            .max(60.0);
        let content_h = (paper
            .h
            .saturating_sub(paper.margin_top + paper.margin_bottom) as f32)
            .max(60.0);

        let aspect = raw_w as f32 / raw_h as f32;
        let is_banner = aspect >= 1.8;

        let (target_w, target_h, rel_x, rel_y, wrap) = if is_banner {
            let mut tw = content_w.min(raw_w as f32).max(60.0).min(content_w);
            let mut th = tw / aspect;
            if th > content_h {
                th = content_h;
                tw = (th * aspect).min(content_w);
            }
            let offset_x = ((content_w - tw) * 0.5).max(0.0);
            let offset_y = 20.0f32.min((content_h - th).max(0.0));
            (tw, th, offset_x, offset_y, ImageWrapMode::BlockCenter)
        } else {
            let mut tw = (content_w * 0.70)
                .min(raw_w as f32)
                .max(60.0f32.min(content_w));
            let mut th = tw / aspect;
            let max_h = content_h * 0.85;
            if th > max_h {
                th = max_h;
                tw = (th * aspect).min(content_w);
            }
            let offset_x = 20.0f32.min((content_w - tw).max(0.0));
            let offset_y = 40.0f32.min((content_h - th).max(0.0));
            (tw, th, offset_x, offset_y, ImageWrapMode::FloatLeft)
        };

        let rgba = dyn_img.to_rgba8();
        let pixels: Arc<[u32]> = rgba
            .pixels()
            .map(|p| {
                ((p[3] as u32) << 24) | ((p[0] as u32) << 16) | ((p[1] as u32) << 8) | (p[2] as u32)
            })
            .collect::<Vec<u32>>()
            .into();

        self.push_undo_checkpoint();

        let target_page = self.richtext.active_page_index(&self.desk.paper, self.desk.scroll_y);
        let new_id = self.next_plate_id;
        self.next_plate_id += 1;

        let plate = EmbeddedPlate {
            id: new_id,
            page_index: target_page,
            rel_x,
            rel_y,
            width: target_w,
            height: target_h,
            wrap,
            pixels,
            img_w: raw_w,
            img_h: raw_h,
        };

        self.richtext.plates.push(plate);
        self.richtext.selected_plate_id = Some(new_id);
        self.richtext.is_dirty = true;
        self.sync_style_intent_from_caret(true);
        self.sync_richtext_to_tab(true);

        Ok(())
    }

    pub fn handle_mouse_move(&mut self, mx: isize, my: isize) -> bool {
        if self.shutdown.is_active() || !self.splash.is_finished {
            return false;
        }
        if self.active_modal.is_open() {
            return true;
        }

        let mut repaint = false;
        if self.is_selecting_text
            || self.richtext.resizing_handle.is_some()
            || self.richtext.is_moving_plate
        {
            self.richtext
                .handle_mouse_drag_text(mx, my, &self.desk.paper, self.desk.scroll_y);
            repaint = true;
        }

        repaint |= self.chrome.handle_mouse_move(mx, my, self.fb_w, self.fb_h);
        repaint |= self
            .desk
            .handle_mouse_move(mx, my, &self.session, self.fb_w, self.fb_h);
        repaint
    }

    pub fn handle_mouse_down(&mut self, mx: isize, my: isize) -> EditorAction {
        if self.shutdown.is_active() {
            return EditorAction::None;
        }
        if !self.splash.is_finished {
            self.finish_splash();
            return EditorAction::None;
        }

        if self.chrome.handle_mouse_down(mx, my, self.fb_w, self.fb_h) {
            return EditorAction::None;
        }

        if self.active_modal.is_open() {
            return EditorAction::None;
        }

        if self
            .desk
            .handle_mouse_down(mx, my, &self.session, self.fb_w, self.fb_h)
        {
            return EditorAction::None;
        }

        let px = self.desk.paper.x;
        let py = self.desk.paper.y;
        let pw = self.desk.paper.w as isize;
        let ph = self.desk.paper.h as isize;
        let plate_chrome_hit = self.richtext.hit_test_active_plate_chrome(
            mx,
            my,
            &self.desk.paper,
            self.desk.scroll_y,
        );

        if plate_chrome_hit || (mx >= px && mx < px + pw && my >= py && my < py + ph) {
            let before_buf = self.richtext.doc.clone();
            let before_plates = self.richtext.plates.clone();
            let cur_pos = self.richtext.cursor_pos;
            let cur_sel = self.richtext.selection_anchor;

            self.richtext
                .handle_mouse_down_text(mx, my, &self.desk.paper, self.desk.scroll_y);

            if self.richtext.is_moving_plate || self.richtext.resizing_handle.is_some() {
                self.session.active_tab_mut().undo_ring.push_checkpoint(
                    &before_buf,
                    &before_plates,
                    cur_pos,
                    cur_sel,
                );
                self.sync_style_intent_from_caret(true);
            } else {
                self.is_selecting_text = true;
                self.sync_style_intent_from_caret(false);
            }
        }

        EditorAction::None
    }

    pub fn handle_mouse_up(&mut self, mx: isize, my: isize) -> EditorAction {
        if self.shutdown.is_active() || !self.splash.is_finished {
            return EditorAction::None;
        }

        let was_moving = self.richtext.is_moving_plate;
        let was_resizing = self.richtext.resizing_handle.is_some();

        if self.is_selecting_text || was_resizing || was_moving {
            self.richtext.handle_mouse_up_text();
            self.is_selecting_text = false;
            self.sync_style_intent_from_caret(false);
            if was_moving || was_resizing {
                self.sync_richtext_to_tab(true);
            }
        }

        match self.chrome.handle_mouse_up(mx, my, self.fb_w, self.fb_h) {
            ChromeAction::Minimize => return EditorAction::MinimizeWindow,
            ChromeAction::CloseRequested => {
                self.request_shutdown();
                return EditorAction::RequestShutdown;
            }
            ChromeAction::None => {}
        }

        if self.active_modal.is_open() {
            match modals::hit_test_active_modal(&self.active_modal, mx, my, self.fb_w, self.fb_h) {
                ModalButtonAction::CloseModal
                | ModalButtonAction::PassphraseCancel
                | ModalButtonAction::GuardCancel => {
                    self.active_modal.purge_secrets();
                    self.active_modal = ActiveModal::None;
                }
                ModalButtonAction::CatalogSelectRow(idx) => {
                    if let ActiveModal::CitadelCatalog { selected_idx, .. } = &mut self.active_modal
                    {
                        *selected_idx = Some(idx);
                    }
                }
                ModalButtonAction::CatalogOpenSelected => {
                    return self.handle_modal_enter();
                }
                ModalButtonAction::CatalogDeleteSelected => {
                    let target = match &self.active_modal {
                        ActiveModal::CitadelCatalog {
                            rows,
                            selected_idx: Some(idx),
                            total_sectors,
                            ..
                        } => rows.get(*idx).map(|r| (r.id, r.title.clone(), *total_sectors)),
                        _ => None,
                    };
                    if let Some((doc_id, title, sectors)) = target {
                        self.active_modal = ActiveModal::new_passphrase(
                            PassphraseMode::DeleteEntry { doc_id },
                            title,
                            sectors,
                            None,
                        );
                    }
                }
                ModalButtonAction::PassphraseConfirm => {
                    return self.confirm_passphrase_modal();
                }
                ModalButtonAction::GuardSave => {
                    if let ActiveModal::UnsavedExitGuard { dirty_tab_idx, .. } = self.active_modal
                    {
                        return EditorAction::GuardSaveTab(dirty_tab_idx);
                    }
                }
                ModalButtonAction::GuardDiscard => {
                    let modal = std::mem::replace(&mut self.active_modal, ActiveModal::None);
                    if let ActiveModal::UnsavedExitGuard {
                        target,
                        dirty_tab_idx,
                        ..
                    } = modal
                    {
                        match target {
                            ExitGuardTarget::CloseTab(idx) => {
                                if self.session.close_tab(idx) {
                                    self.load_tab_to_richtext();
                                }
                            }
                            ExitGuardTarget::QuitApp => {
                                if dirty_tab_idx < self.session.tabs.len() {
                                    self.session.tabs[dirty_tab_idx].is_dirty = false;
                                }
                                self.request_shutdown();
                            }
                        }
                    }
                }
                ModalButtonAction::None => {}
            }
            return EditorAction::None;
        }

        let was_margin_drag = matches!(
            self.desk.drag_target,
            DragTarget::DraggingMarginLeft { .. }
                | DragTarget::DraggingMarginRight { .. }
                | DragTarget::DraggingMarginTop { .. }
                | DragTarget::DraggingMarginBottom { .. }
        );

        self.sync_richtext_to_tab(false);

        let prev_tab_idx = self.session.active_tab_idx;
        let prev_tab_count = self.session.tabs.len();

        let cmd = self
            .desk
            .handle_mouse_up(mx, my, &mut self.session, self.fb_w, self.fb_h);

        if was_margin_drag {
            self.richtext.is_dirty = true;
        }

        if let CommandAction::CloseTab(idx) = cmd {
            self.request_close_tab(idx);
            return EditorAction::None;
        }

        if self.session.active_tab_idx != prev_tab_idx || self.session.tabs.len() != prev_tab_count
        {
            self.load_tab_to_richtext();
            return EditorAction::None;
        }

        match cmd {
            CommandAction::OpenFile => return EditorAction::OpenFilePicker,
            CommandAction::InsertImagePlate => return EditorAction::OpenImagePlatePicker,
            CommandAction::ToggleHelpGuide => {
                self.active_modal = ActiveModal::HelpCodex;
            }
            CommandAction::Undo => self.handle_undo(),
            CommandAction::Redo => self.handle_redo(),
            CommandAction::SelectAll => self.handle_select_all(),
            CommandAction::SetAlignment(align) => {
                self.push_undo_checkpoint();
                if self.richtext.selected_plate_id.is_some() {
                    self.richtext.align_selected_plate(align, &self.desk.paper);
                    self.desk.active_alignment = match align {
                        TextAlign::Justify => TextAlign::Center,
                        other => other,
                    };
                } else {
                    self.richtext.set_alignment(align);
                }
                self.sync_richtext_to_tab(true);
            }
            CommandAction::SelectListKind(kind) => {
                self.richtext.active_list_kind = kind;
            }
            CommandAction::SelectMarginProfile(_) => {
                self.richtext.is_dirty = true;
                self.sync_richtext_to_tab(true);
            }
            CommandAction::SelectExport(target) => match target {
                ExportTarget::PdfA2b => return EditorAction::ExportDocument(DocFormat::PdfA2b),
                ExportTarget::Docx => return EditorAction::ExportDocument(DocFormat::Docx),
                ExportTarget::Odt => return EditorAction::ExportDocument(DocFormat::Odt),
                ExportTarget::Latex => return EditorAction::ExportDocument(DocFormat::Latex),
                ExportTarget::Markdown => return EditorAction::ExportDocument(DocFormat::Markdown),
                ExportTarget::Txt => return EditorAction::ExportDocument(DocFormat::PlainText),
            },
            CommandAction::SelectCitadel(target) => match target {
                CitadelTarget::OpenVault => self.open_citadel_catalog(None),
                CitadelTarget::SealToVault => self.trigger_seal_active_tab(),
            },
            CommandAction::InsertMath(sym) => {
                self.push_undo_checkpoint();
                self.richtext.insert_latex_macro(sym);
                self.counts_stale = true;
                self.sync_style_intent_from_caret(true);
                self.sync_richtext_to_tab(true);
            }
            CommandAction::ToggleTheme => self.toggle_theme(),
            CommandAction::ToggleNoise => self.toggle_noise(),
            CommandAction::SelectFont(idx) => {
                let font_family = idx_to_font_family(idx);
                self.richtext.active_font = font_family;
                if self.richtext.selection_bounds().is_some() {
                    self.push_undo_checkpoint();
                    self.richtext.apply_font_to_selection(font_family);
                    self.sync_richtext_to_tab(true);
                }
            }
            CommandAction::ToggleBold => {
                let b = self.desk.is_bold_active;
                self.richtext.active_bold = b;
                if self.richtext.selection_bounds().is_some() {
                    self.push_undo_checkpoint();
                    self.richtext.apply_bold_to_selection(b);
                    self.sync_richtext_to_tab(true);
                }
            }
            CommandAction::ToggleItalic => {
                let it = self.desk.is_italic_active;
                self.richtext.active_italic = it;
                if self.richtext.selection_bounds().is_some() {
                    self.push_undo_checkpoint();
                    self.richtext.apply_italic_to_selection(it);
                    self.sync_richtext_to_tab(true);
                }
            }
            CommandAction::DecreaseFontSize | CommandAction::IncreaseFontSize => {
                let pt = self.desk.font_size_pt as f32;
                self.richtext.active_size = pt;
                if self.richtext.selection_bounds().is_some() {
                    self.push_undo_checkpoint();
                    self.richtext.apply_size_to_selection(pt);
                    self.sync_richtext_to_tab(true);
                }
            }
            CommandAction::SelectInk(ink) => {
                self.richtext.active_color = ink;
                if self.richtext.selection_bounds().is_some() {
                    self.push_undo_checkpoint();
                    self.richtext.apply_color_to_selection(ink);
                    self.sync_richtext_to_tab(true);
                }
            }
            _ => {}
        }

        EditorAction::None
    }

    pub fn handle_mouse_wheel(&mut self, delta_y: f32) {
        if !self.shutdown.is_active() && self.splash.is_finished && !self.active_modal.is_open() {
            self.desk.handle_mouse_wheel(delta_y);
        }
    }

    pub fn handle_char(&mut self, ch: char) {
        if self.shutdown.is_active() {
            return;
        }
        if !self.splash.is_finished {
            if ch == '\u{1b}' {
                self.finish_splash();
            }
            return;
        }

        if self.active_modal.is_open() {
            match &mut self.active_modal {
                ActiveModal::CitadelPassphrase { .. } => {
                    if ch == '\n' {
                        let _ = self.confirm_passphrase_modal();
                    } else {
                        self.active_modal.push_passphrase_char(ch);
                    }
                }
                ActiveModal::CitadelCatalog { filter, .. } => {
                    if ch == '\n' {
                        let _ = self.handle_modal_enter();
                    } else if !ch.is_control() && filter.len() < 48 {
                        filter.push(ch);
                        self.refresh_catalog_filter();
                    }
                }
                _ => {}
            }
            return;
        }

        if !ch.is_control() || ch == '\n' {
            let cur_buf = self.richtext.doc.clone();
            let cur_plates = self.richtext.plates.clone();
            let cur_pos = self.richtext.cursor_pos;
            let cur_sel = self.richtext.selection_anchor;

            self.session.active_tab_mut().undo_ring.record_keystroke(
                &cur_buf,
                &cur_plates,
                cur_pos,
                cur_sel,
                ch,
            );
            self.richtext.insert_char(ch);
            self.counts_stale = true;
            self.last_cursor_pos = self.richtext.cursor_pos;
            self.sync_richtext_to_tab(true);
        }
    }

    pub fn handle_backspace(&mut self) {
        if self.shutdown.is_active() || !self.splash.is_finished {
            return;
        }
        if self.active_modal.is_open() {
            match &mut self.active_modal {
                ActiveModal::CitadelPassphrase { .. } => {
                    self.active_modal.pop_passphrase_char();
                }
                ActiveModal::CitadelCatalog { filter, .. } => {
                    filter.pop();
                    self.refresh_catalog_filter();
                }
                _ => {}
            }
            return;
        }

        if let Some(plate_id) = self.richtext.selected_plate_id {
            if let Some(idx) = self.richtext.plates.iter().position(|p| p.id == plate_id) {
                self.push_undo_checkpoint();
                self.richtext.plates.remove(idx);
                self.richtext.selected_plate_id = None;
                self.richtext.resizing_handle = None;
                self.richtext.is_moving_plate = false;
                self.richtext.is_dirty = true;
                self.sync_richtext_to_tab(true);
                return;
            }
        }

        self.push_undo_checkpoint();
        self.richtext.delete_backwards();
        self.counts_stale = true;
        self.sync_style_intent_from_caret(true);
        self.sync_richtext_to_tab(true);
    }

    pub fn handle_delete(&mut self) {
        if self.shutdown.is_active() || !self.splash.is_finished || self.active_modal.is_open() {
            return;
        }
        if let Some(plate_id) = self.richtext.selected_plate_id {
            if let Some(idx) = self.richtext.plates.iter().position(|p| p.id == plate_id) {
                self.push_undo_checkpoint();
                self.richtext.plates.remove(idx);
                self.richtext.selected_plate_id = None;
                self.richtext.resizing_handle = None;
                self.richtext.is_moving_plate = false;
                self.richtext.is_dirty = true;
                self.sync_richtext_to_tab(true);
                return;
            }
        }

        self.push_undo_checkpoint();
        self.richtext.delete_forwards();
        self.counts_stale = true;
        self.sync_style_intent_from_caret(true);
        self.sync_richtext_to_tab(true);
    }

    pub fn handle_escape(&mut self) {
        if !self.splash.is_finished {
            self.finish_splash();
        } else if self.active_modal.is_open() {
            self.active_modal.purge_secrets();
            self.active_modal = ActiveModal::None;
        } else if self.desk.active_dropdown != ActiveDropdown::None {
            self.desk.active_dropdown = ActiveDropdown::None;
        } else if self.richtext.selection_bounds().is_some()
            || self.richtext.selected_plate_id.is_some()
        {
            self.richtext.clear_selection();
        }
    }

    fn blit_cached_backdrop(&mut self, fb: &mut [u32], fb_w: usize, fb_h: usize) {
        let needed_len = fb_w * fb_h;
        let bg_key = (fb_w, fb_h, self.is_dark_mode);
        if self.cached_bg_key != Some(bg_key) || self.cached_bg.len() != needed_len {
            self.cached_bg.resize(needed_len, 0);
            let bg_slice = if self.is_dark_mode {
                &self.assets.bg_night_pixels
            } else {
                &self.assets.bg_day_pixels
            };
            blit_backdrop_scaled(
                &mut self.cached_bg,
                fb_w,
                fb_h,
                bg_slice,
                self.assets.bg_w,
                self.assets.bg_h,
            );

            let logo_x = fb_w.saturating_sub(self.assets.logo_w + 24) as isize;
            let logo_y = fb_h.saturating_sub(self.assets.logo_h + 16) as isize;
            let ly_start = (-logo_y).max(0) as usize;
            let ly_end =
                ((fb_h as isize - logo_y).min(self.assets.logo_h as isize)).max(0) as usize;
            let lx_start = (-logo_x).max(0) as usize;
            let lx_end =
                ((fb_w as isize - logo_x).min(self.assets.logo_w as isize)).max(0) as usize;

            for ly in ly_start..ly_end {
                let py = (logo_y + ly as isize) as usize;
                let dst_row = py * fb_w;
                let src_row = ly * self.assets.logo_w;
                for lx in lx_start..lx_end {
                    let pixel = self.assets.logo_pixels[src_row + lx];
                    let alpha_raw = (pixel >> 24) & 0xFF;
                    let net_alpha = ((alpha_raw * 153) >> 8) as u8;
                    if net_alpha > 2 {
                        let px = (logo_x + lx as isize) as usize;
                        let idx = dst_row + px;
                        let draw_color = if self.is_dark_mode {
                            0x00FEFEFE
                        } else {
                            pixel & 0x00FFFFFF
                        };
                        self.cached_bg[idx] =
                            blend_8bit(self.cached_bg[idx], draw_color, net_alpha);
                    }
                }
            }
            self.cached_bg_key = Some(bg_key);
        }

        fb[..needed_len].copy_from_slice(&self.cached_bg);
    }

    pub fn render(
        &mut self,
        fb: &mut [u32],
        fb_w: usize,
        fb_h: usize,
        mx: isize,
        my: isize,
    ) -> bool {
        if fb_w < 100 || fb_h < 100 || fb.len() < fb_w * fb_h {
            return false;
        }
        self.fb_w = fb_w;
        self.fb_h = fb_h;

        self.poll_vault_job();
        if let Some((_, _, exp)) = self.status_toast {
            if Instant::now() >= exp {
                self.status_toast = None;
            }
        }

        let now = Instant::now();
        let dt = now.duration_since(self.last_frame_time).as_secs_f64();
        self.last_frame_time = now;

        if !self.splash.is_finished {
            self.splash.update(dt);
            if self.splash.is_finished {
                self.assets.release_splash_blur();
                self.open_session_unlock_modal();
            }
        }

        if !self.splash.is_finished {
            let t = self.splash.elapsed_time;
            let focus_progress = if t > 8.80 {
                ((t - 8.80) / 1.20).clamp(0.0, 1.0) as f32
            } else {
                0.0
            };

            let blurred = self
                .assets
                .bg_blurred_pixels
                .as_deref()
                .unwrap_or(&self.assets.bg_day_pixels);

            if focus_progress <= 0.001 {
                blit_backdrop_scaled(fb, fb_w, fb_h, blurred, self.assets.bg_w, self.assets.bg_h);
            } else if focus_progress >= 0.999 {
                blit_backdrop_scaled(
                    fb,
                    fb_w,
                    fb_h,
                    &self.assets.bg_day_pixels,
                    self.assets.bg_w,
                    self.assets.bg_h,
                );
            } else {
                let alpha_u8 = (focus_progress * 255.0).round() as u8;
                blit_backdrop_crossfade(
                    fb,
                    fb_w,
                    fb_h,
                    blurred,
                    &self.assets.bg_day_pixels,
                    self.assets.bg_w,
                    self.assets.bg_h,
                    alpha_u8,
                );
            }

            const SP_W: usize = 950;
            const SP_H: usize = 540;
            let sp_x = ((fb_w.saturating_sub(SP_W)) / 2) as isize;
            let sp_y = ((fb_h.saturating_sub(SP_H)) / 2) as isize;

            let master_fade = if t > 8.80 {
                ((10.00 - t) / 1.20).clamp(0.0, 1.0) as f32
            } else {
                1.0
            };

            if master_fade > 0.001 {
                draw_plateau_shadow(fb, fb_w, fb_h, sp_x, sp_y, SP_W, SP_H, 16);
                fill_rect(fb, fb_w, fb_h, sp_x, sp_y, SP_W, SP_H, CANVAS_COLOR);

                if let Some(ref sp) = self.assets.splash_assets {
                    let bg_progress = ((t / 7.50).clamp(0.0, 1.0).powi(2) as f32) * master_fade;
                    if bg_progress > 0.001 {
                        blit_splash_layer(
                            fb,
                            fb_w,
                            fb_h,
                            sp_x,
                            sp_y,
                            &sp.bg_pixels,
                            sp.bg_w,
                            SP_H.min(sp.bg_pixels.len() / sp.bg_w.max(1)),
                            bg_progress,
                        );
                    }

                    if t >= 0.50 {
                        let raw_p = ((t - 0.50) / 2.70).clamp(0.0, 1.0) as f32;
                        let exp = raw_p * raw_p * (3.0 - 2.0 * raw_p) * master_fade;
                        let art_x = sp_x + ((SP_W.saturating_sub(sp.art_w)) / 2) as isize;
                        let art_y = sp_y + 55;
                        blit_splash_layer(
                            fb,
                            fb_w,
                            fb_h,
                            art_x,
                            art_y,
                            &sp.art_pixels,
                            sp.art_w,
                            sp.art_h,
                            exp,
                        );
                    }

                    if t >= 2.20 {
                        let wave_p = ((t - 2.20) / 3.40).clamp(0.0, 1.0) as f32;
                        let wave_base = wave_p * (sp.title_w as f32 + 40.0) - 20.0;
                        let tit_x = sp_x + ((SP_W.saturating_sub(sp.title_w)) / 2) as isize;
                        let tit_y = sp_y + 375;

                        let tw = sp.title_w;
                        let th = sp.title_h;
                        let dx_start = (-tit_x).max(0) as usize;
                        let dx_clip = tw.min((fb_w as isize - tit_x).max(0) as usize);
                        let master_scale = (master_fade * 256.0).round() as u32;

                        for dy in 0..th {
                            let py = tit_y + dy as isize;
                            if py < 0 || (py as usize) >= fb_h {
                                continue;
                            }
                            let wave_off = 3.0 * ((dy as f32 * 0.12) + (t as f32 * 3.5)).sin();
                            let thresh = wave_base + wave_off;
                            if thresh < 0.0 {
                                continue;
                            }
                            let reveal_end = ((thresh.floor() as usize) + 1).min(dx_clip);
                            if dx_start >= reveal_end {
                                continue;
                            }

                            let dst_row = (py as usize) * fb_w
                                + (tit_x as isize + dx_start as isize) as usize;
                            let src_row = dy * tw;

                            for dx in dx_start..reveal_end {
                                let p = sp.title_pixels[src_row + dx];
                                let na = (p >> 24) & 0xFF;
                                let a = ((na * master_scale) >> 8).min(255) as u8;
                                if a > 2 {
                                    let idx = dst_row + (dx - dx_start);
                                    fb[idx] = blend_8bit(fb[idx], p, a);
                                }
                            }
                        }
                    }
                }

                if t >= 4.80 {
                    let logo_a = (((t - 4.80) / 1.80).clamp(0.0, 1.0) as f32) * 0.60 * master_fade;
                    let lg_x = sp_x + ((SP_W.saturating_sub(self.assets.logo_w)) / 2) as isize;
                    let lg_y = sp_y + 485;
                    blit_splash_layer(
                        fb,
                        fb_w,
                        fb_h,
                        lg_x,
                        lg_y,
                        &self.assets.logo_pixels,
                        self.assets.logo_w,
                        self.assets.logo_h,
                        logo_a,
                    );
                }
            }

            let chrome_pal = if self.is_dark_mode {
                ChromePalette::dark()
            } else {
                ChromePalette::light()
            };
            self.chrome.render(fb, fb_w, fb_h, &chrome_pal, mx, my);
            return false;
        }

        self.desk
            .update_geometry(fb_w, fb_h, &self.assets.foundry.inter_reg);
        self.desk.can_undo = self.session.active_tab().undo_ring.can_undo();
        self.desk.can_redo = self.session.active_tab().undo_ring.can_redo();
        self.desk.show_help_modal = matches!(self.active_modal, ActiveModal::HelpCodex);

        self.sync_style_intent_from_caret(false);

        self.blit_cached_backdrop(fb, fb_w, fb_h);

        let chrome_pal = if self.is_dark_mode {
            ChromePalette::dark()
        } else {
            ChromePalette::light()
        };
        self.chrome.render(fb, fb_w, fb_h, &chrome_pal, mx, my);

        let desk_pal = if self.is_dark_mode {
            DeskPalette::dark()
        } else {
            DeskPalette::light()
        };
        if self.richtext.is_dirty || self.counts_stale {
            self.cached_words_count = self.richtext.doc.text.split_whitespace().count();
            self.cached_chars_count = self.richtext.doc.text.chars().count();
            self.counts_stale = false;
        }
        let words_count = self.cached_words_count;
        let chars_count = self.cached_chars_count;
        let p_alpha = self.shutdown.plateau_alpha();

        let toast_view: Option<(&str, bool)> = if let Some(ref job) = self.vault_job {
            Some((job.label.as_str(), false))
        } else {
            self.status_toast
                .as_ref()
                .map(|(msg, is_err, _)| (msg.as_str(), *is_err))
        };

        self.desk.render(
            fb,
            fb_w,
            fb_h,
            &desk_pal,
            &mut self.richtext.glyph_cache,
            &self.assets.foundry.inter_reg,
            &self.session,
            words_count,
            chars_count,
            p_alpha,
            self.is_dark_mode,
            self.noise_ctrl.is_active,
            toast_view,
        );

        let font_set = FontSet {
            foundry: &self.assets.foundry,
        };
        self.richtext.render(
            fb,
            fb_w,
            fb_h,
            &self.desk.paper,
            &font_set,
            self.desk.scroll_y,
            self.is_dark_mode,
        );

        self.desk.total_pages = self.richtext.total_pages;

        self.desk.render_rulers(
            fb,
            fb_w,
            fb_h,
            &desk_pal,
            &mut self.richtext.glyph_cache,
            &self.assets.foundry.inter_reg,
            mx,
            my,
        );
        self.desk.render_guides(fb, fb_w, fb_h, &desk_pal, mx, my);

        self.desk.render_dropdown_overlays(
            fb,
            fb_w,
            fb_h,
            &desk_pal,
            &mut self.richtext.glyph_cache,
            &self.assets.foundry.inter_reg,
        );

        modals::render_active_modal(
            &self.active_modal,
            fb,
            fb_w,
            fb_h,
            &desk_pal,
            &mut self.richtext.glyph_cache,
            &self.assets.foundry.inter_reg,
            self.desk.locale,
            mx,
            my,
        );

        if self.shutdown.is_active() {
            self.noise_ctrl
                .set_volume(self.shutdown.audio_attenuation());
            return self.shutdown.update_and_render(
                fb,
                fb_w,
                fb_h,
                Some((
                    &self.assets.enmei_pixels,
                    self.assets.enmei_w,
                    self.assets.enmei_h,
                )),
            );
        }

        false
    }
}

#[inline(always)]
fn doc_format_to_vault(fmt: DocFormat) -> DocumentFormat {
    match fmt {
        DocFormat::Markdown => DocumentFormat::Markdown,
        DocFormat::Latex => DocumentFormat::LaTeX,
        DocFormat::Docx => DocumentFormat::Docx,
        DocFormat::Odt => DocumentFormat::Odt,
        DocFormat::PlainText => DocumentFormat::PlainText,
        DocFormat::PdfA2b => DocumentFormat::PdfReport,
        DocFormat::VaultCodex | DocFormat::Neutral => DocumentFormat::RichCodex,
    }
}

#[inline(always)]
fn vault_format_to_doc(fmt: DocumentFormat) -> DocFormat {
    match fmt {
        DocumentFormat::Markdown => DocFormat::Markdown,
        DocumentFormat::LaTeX => DocFormat::Latex,
        DocumentFormat::Docx => DocFormat::Docx,
        DocumentFormat::Odt => DocFormat::Odt,
        DocumentFormat::PlainText | DocumentFormat::Html => DocFormat::PlainText,
        DocumentFormat::PdfReport => DocFormat::PdfA2b,
        DocumentFormat::RichCodex => DocFormat::VaultCodex,
    }
}

#[inline(always)]
fn font_family_to_idx(family: FontFamily) -> usize {
    match family {
        FontFamily::Spectral => 0,
        FontFamily::Vollkorn => 1,
        FontFamily::EBGaramond => 2,
        FontFamily::Cardo => 3,
        FontFamily::CourierPrime => 4,
        FontFamily::JetBrainsMono => 5,
        FontFamily::NewCMMath => 6,
        FontFamily::InterUI => 7,
    }
}

#[inline(always)]
fn idx_to_font_family(idx: usize) -> FontFamily {
    match idx {
        0 => FontFamily::Spectral,
        1 => FontFamily::Vollkorn,
        2 => FontFamily::EBGaramond,
        3 => FontFamily::Cardo,
        4 => FontFamily::CourierPrime,
        5 => FontFamily::JetBrainsMono,
        6 => FontFamily::NewCMMath,
        _ => FontFamily::InterUI,
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_backdrop_crossfade(
    fb: &mut [u32],
    fb_w: usize,
    fb_h: usize,
    blurred: &[u32],
    sharp: &[u32],
    src_w: usize,
    src_h: usize,
    alpha_u8: u8,
) {
    if src_w == 0 || src_h == 0 || blurred.len() < src_w * src_h || sharp.len() < src_w * src_h {
        return;
    }
    let step_x = ((src_w << 16) / fb_w) as u32;
    let step_y = ((src_h << 16) / fb_h) as u32;
    let max_sx = src_w - 1;
    let max_sy = src_h - 1;
    let mut fp_y = 0u32;

    for y in 0..fb_h {
        let sy = ((fp_y >> 16) as usize).min(max_sy);
        let dst_row = y * fb_w;
        let src_row = sy * src_w;
        let mut fp_x = 0u32;
        for x in 0..fb_w {
            let sx = ((fp_x >> 16) as usize).min(max_sx);
            let s_idx = src_row + sx;
            fb[dst_row + x] = blend_8bit(blurred[s_idx], sharp[s_idx], alpha_u8);
            fp_x = fp_x.wrapping_add(step_x);
        }
        fp_y = fp_y.wrapping_add(step_y);
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_splash_layer(
    fb: &mut [u32],
    fb_w: usize,
    fb_h: usize,
    dst_x: isize,
    dst_y: isize,
    src: &[u32],
    src_w: usize,
    src_h: usize,
    opacity: f32,
) {
    if src_w == 0 || src_h == 0 || opacity <= 0.004 || src.len() < src_w * src_h {
        return;
    }
    let scale_u32 = (opacity.clamp(0.0, 1.0) * 256.0).round() as u32;
    if scale_u32 == 0 {
        return;
    }

    let y_start = (-dst_y).max(0) as usize;
    let y_end = ((fb_h as isize - dst_y).min(src_h as isize)).max(0) as usize;
    let x_start = (-dst_x).max(0) as usize;
    let x_end = ((fb_w as isize - dst_x).min(src_w as isize)).max(0) as usize;

    for dy in y_start..y_end {
        let py = (dst_y + dy as isize) as usize;
        let dst_row = py * fb_w;
        let src_row = dy * src_w;
        for dx in x_start..x_end {
            let px = (dst_x + dx as isize) as usize;
            let p = src[src_row + dx];
            let native_a = (p >> 24) & 0xFF;
            let cov = ((native_a * scale_u32) >> 8).min(255) as u8;
            if cov > 2 {
                let idx = dst_row + px;
                fb[idx] = blend_8bit(fb[idx], p, cov);
            }
        }
    }
}
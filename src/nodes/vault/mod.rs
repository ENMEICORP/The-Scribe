//! THE SCRIBE // NODE 03: VIRTUAL SECTOR CONTAINER & 8 GiB IN-EXECUTABLE VAULT
//! Centennial Standard 2098 | ENMEICORP Doneware Invariance
//!
//! - 8 GiB Dynamic Ballooning Engine (131,072 × 64 KiB sectors, pure u64 streaming).
//! - Optimal RS(255, 223) with 16×16 Cache-Tiled 256-way Rectangular Interleaving
//!   (heals any 4 KiB burst wipe) + Triple Modular Redundancy (3× TMR) sector headers.
//! - Slice-by-8 Table-Driven IEEE 802.3 CRC-32.
//! - Per-save CSPRNG 16-byte salt, cached/single Argon2id KDF, unique per-sector 12-byte nonce,
//!   and ChaCha20-Poly1305 AEAD bound to (doc_id, chunk_index, generation).
//! - Catalog-Indexed Lazy Mount + Stripped in-memory SQLite Catalog (`rusqlite`).
//! - Extension-safe Atomic Shadow-Swap (Windows & extensionless Linux ELFs).

pub mod citadel;

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use argon2::Argon2;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use reedsolomon::ReedSolomon;
use rusqlite::{Connection, Row, params};

use self::citadel::{CitadelSentinel, MemorySanctum, SecretKeyGuard, fill_csprng};

// =========================================================================
// GEOMETRY & 8 GiB BUDGET CONSTANTS
// =========================================================================

pub const SECTOR_SIZE: usize = 65_536; // 64 KiB
pub const SECTOR_HEADER_SIZE: usize = 256; // 3 × 76-byte TMR header + 28 B pad
pub const SECTOR_HEADER_COPY_SIZE: usize = 76;
pub const SECTOR_ECC_PAYLOAD_SIZE: usize = 65_280; // 256 codewords × 255 bytes
pub const NET_SECTOR_DATA_CAPACITY: usize = 57_088; // 256 codewords × 223 bytes
pub const RS_CODEWORD_COUNT: usize = 256;
pub const RS_CODEWORD_BYTES: usize = 255;
pub const AEAD_TAG_SIZE: usize = 16;
pub const MAX_ENCRYPTED_CHUNK_PLAIN: usize = NET_SECTOR_DATA_CAPACITY - AEAD_TAG_SIZE;

pub const MAX_VAULT_BYTES: u64 = 8 * 1024 * 1024 * 1024; // 8 GiB Ceiling
pub const MAX_SECTORS: u32 = (MAX_VAULT_BYTES / SECTOR_SIZE as u64) as u32; // 131,072

pub const SECTOR_MAGIC: &[u8; 8] = b"TSCRSECT";
pub const TRAILER_MAGIC: &[u8; 13] = b"TSCRVAULT\x02\x00\x00\x00";
pub const TRAILER_END_SIGIL: &[u8; 16] = b"ENMEICORP2098END";
pub const TRAILER_SIZE: usize = 128;

pub const FLAG_ENCRYPTED: u32 = 0x01;
pub const FLAG_TOMB_FROZEN: u32 = 0x02;
pub const FLAG_COMPRESSED: u32 = 0x04;
pub const FLAG_SUPERBLOCK: u32 = 0x08;
pub const FLAG_ASSET_PAYLOAD: u32 = 0x10;

static SHARED_RS: OnceLock<ReedSolomon> = OnceLock::new();

#[inline]
fn shared_rs() -> &'static ReedSolomon {
    SHARED_RS.get_or_init(ReedSolomon::default)
}

// =========================================================================
// PURE-RUST SLICE-BY-8 IEEE 802.3 CRC-32
// =========================================================================

const fn build_crc32_tables() -> [[u32; 256]; 8] {
    let mut tables = [[0u32; 256]; 8];
    let mut i = 0usize;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0usize;
        while bit < 8 {
            let mask = (crc & 1).wrapping_neg() & 0xEDB8_8320;
            crc = (crc >> 1) ^ mask;
            bit += 1;
        }
        tables[0][i] = crc;
        i += 1;
    }

    let mut t = 1usize;
    while t < 8 {
        let mut j = 0usize;
        while j < 256 {
            let prev = tables[t - 1][j];
            tables[t][j] = (prev >> 8) ^ tables[0][(prev & 0xFF) as usize];
            j += 1;
        }
        t += 1;
    }
    tables
}

const CRC32_T: [[u32; 256]; 8] = build_crc32_tables();

#[inline]
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    let mut chunks = data.chunks_exact(8);
    for c in &mut chunks {
        let lo = u32::from_le_bytes([c[0], c[1], c[2], c[3]]) ^ crc;
        let hi = u32::from_le_bytes([c[4], c[5], c[6], c[7]]);
        crc = CRC32_T[7][(lo & 0xFF) as usize]
            ^ CRC32_T[6][((lo >> 8) & 0xFF) as usize]
            ^ CRC32_T[5][((lo >> 16) & 0xFF) as usize]
            ^ CRC32_T[4][((lo >> 24) & 0xFF) as usize]
            ^ CRC32_T[3][(hi & 0xFF) as usize]
            ^ CRC32_T[2][((hi >> 8) & 0xFF) as usize]
            ^ CRC32_T[1][((hi >> 16) & 0xFF) as usize]
            ^ CRC32_T[0][((hi >> 24) & 0xFF) as usize];
    }
    for &byte in chunks.remainder() {
        crc = (crc >> 8) ^ CRC32_T[0][((crc ^ byte as u32) & 0xFF) as usize];
    }
    !crc
}

// =========================================================================
// ERROR TYPES
// =========================================================================

#[derive(Debug)]
pub enum VaultError {
    Io(std::io::Error),
    CorruptedHeader,
    CrcMismatch,
    FecUncorrectable(String),
    CryptoError,
    TombLocked,
    CapacityExceeded,
    InvalidMagic,
    SecurityBreach,
    NotFound,
    Sqlite(String),
}

impl From<std::io::Error> for VaultError {
    fn from(err: std::io::Error) -> Self {
        VaultError::Io(err)
    }
}

impl From<rusqlite::Error> for VaultError {
    fn from(err: rusqlite::Error) -> Self {
        VaultError::Sqlite(err.to_string())
    }
}

// =========================================================================
// MULTI-FORMAT CODEX & ASSET DATA MODEL
// =========================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentFormat {
    Markdown = 0,
    LaTeX = 1,
    Docx = 2,
    #[allow(dead_code)]
    Html = 3, // Reserved legacy discriminant to preserve Odt..PdfReport IDs
    Odt = 4,
    PlainText = 5,
    RichCodex = 6,
    PdfReport = 7,
}

impl DocumentFormat {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => DocumentFormat::LaTeX,
            2 => DocumentFormat::Docx,
            3 => DocumentFormat::Html,
            4 => DocumentFormat::Odt,
            5 => DocumentFormat::PlainText,
            6 => DocumentFormat::RichCodex,
            7 => DocumentFormat::PdfReport,
            _ => DocumentFormat::Markdown,
        }
    }

    pub fn to_u8(self) -> u8 {
        self as u8
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetKind {
    Svg = 0,
    Png = 1,
    WebP = 2,
    Jpeg = 3,
}

impl AssetKind {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => AssetKind::Png,
            2 => AssetKind::WebP,
            3 => AssetKind::Jpeg,
            _ => AssetKind::Svg,
        }
    }

    pub fn to_u8(self) -> u8 {
        self as u8
    }
}

#[derive(Debug, Clone)]
pub struct EmbeddedAsset {
    pub asset_id: u64,
    pub kind: AssetKind,
    pub name: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct CodexSynapse {
    pub target_id: u64,
    pub relation: String,
    pub weight: f32,
}

#[derive(Debug, Clone)]
pub struct CodexDocument {
    pub id: u64,
    pub format: DocumentFormat,
    pub title: String,
    pub body: Vec<u8>,
    pub assets: Vec<EmbeddedAsset>,
    pub synapses: Vec<CodexSynapse>,
    pub created_at: u64,
    pub updated_at: u64,
    pub is_encrypted: bool,
}

impl CodexDocument {
    pub fn new(id: u64, format: DocumentFormat, title: String, body: Vec<u8>) -> Self {
        Self {
            id,
            format,
            title,
            body,
            assets: Vec::new(),
            synapses: Vec::new(),
            created_at: 0,
            updated_at: 0,
            is_encrypted: false,
        }
    }

    pub fn serialize(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&self.id.to_le_bytes());
        out.push(self.format.to_u8());
        out.push(if self.is_encrypted { 1 } else { 0 });
        out.extend_from_slice(&self.created_at.to_le_bytes());
        out.extend_from_slice(&self.updated_at.to_le_bytes());

        let title_bytes = self.title.as_bytes();
        out.extend_from_slice(&(title_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(title_bytes);

        out.extend_from_slice(&(self.assets.len() as u16).to_le_bytes());
        for asset in &self.assets {
            out.extend_from_slice(&asset.asset_id.to_le_bytes());
            out.push(asset.kind.to_u8());
            let name_bytes = asset.name.as_bytes();
            out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            out.extend_from_slice(name_bytes);
            out.extend_from_slice(&(asset.data.len() as u32).to_le_bytes());
            out.extend_from_slice(&asset.data);
        }

        out.extend_from_slice(&(self.synapses.len() as u16).to_le_bytes());
        for syn in &self.synapses {
            out.extend_from_slice(&syn.target_id.to_le_bytes());
            let rel_bytes = syn.relation.as_bytes();
            out.extend_from_slice(&(rel_bytes.len() as u16).to_le_bytes());
            out.extend_from_slice(rel_bytes);
            out.extend_from_slice(&syn.weight.to_le_bytes());
        }

        out.extend_from_slice(&(self.body.len() as u32).to_le_bytes());
        out.extend_from_slice(&self.body);

        out
    }

    pub fn deserialize(data: &[u8]) -> Result<Self, VaultError> {
        if data.len() < 28 {
            return Err(VaultError::CorruptedHeader);
        }
        let mut cursor = 0;

        let id = u64::from_le_bytes(data[cursor..cursor + 8].try_into().unwrap());
        cursor += 8;

        let format = DocumentFormat::from_u8(data[cursor]);
        cursor += 1;

        let is_encrypted = data[cursor] != 0;
        cursor += 1;

        let created_at = u64::from_le_bytes(data[cursor..cursor + 8].try_into().unwrap());
        cursor += 8;

        let updated_at = u64::from_le_bytes(data[cursor..cursor + 8].try_into().unwrap());
        cursor += 8;

        let title_len = u16::from_le_bytes(data[cursor..cursor + 2].try_into().unwrap()) as usize;
        cursor += 2;
        if cursor + title_len > data.len() {
            return Err(VaultError::CorruptedHeader);
        }
        let title = String::from_utf8_lossy(&data[cursor..cursor + title_len]).into_owned();
        cursor += title_len;

        if cursor + 2 > data.len() {
            return Err(VaultError::CorruptedHeader);
        }
        let asset_count = u16::from_le_bytes(data[cursor..cursor + 2].try_into().unwrap()) as usize;
        cursor += 2;
        let mut assets = Vec::with_capacity(asset_count);
        for _ in 0..asset_count {
            if cursor + 11 > data.len() {
                return Err(VaultError::CorruptedHeader);
            }
            let asset_id = u64::from_le_bytes(data[cursor..cursor + 8].try_into().unwrap());
            cursor += 8;
            let kind = AssetKind::from_u8(data[cursor]);
            cursor += 1;
            let name_len =
                u16::from_le_bytes(data[cursor..cursor + 2].try_into().unwrap()) as usize;
            cursor += 2;
            if cursor + name_len + 4 > data.len() {
                return Err(VaultError::CorruptedHeader);
            }
            let name = String::from_utf8_lossy(&data[cursor..cursor + name_len]).into_owned();
            cursor += name_len;
            let d_len = u32::from_le_bytes(data[cursor..cursor + 4].try_into().unwrap()) as usize;
            cursor += 4;
            if cursor + d_len > data.len() {
                return Err(VaultError::CorruptedHeader);
            }
            let asset_data = data[cursor..cursor + d_len].to_vec();
            cursor += d_len;
            assets.push(EmbeddedAsset {
                asset_id,
                kind,
                name,
                data: asset_data,
            });
        }

        if cursor + 2 > data.len() {
            return Err(VaultError::CorruptedHeader);
        }
        let syn_count = u16::from_le_bytes(data[cursor..cursor + 2].try_into().unwrap()) as usize;
        cursor += 2;
        let mut synapses = Vec::with_capacity(syn_count);
        for _ in 0..syn_count {
            if cursor + 14 > data.len() {
                return Err(VaultError::CorruptedHeader);
            }
            let target_id = u64::from_le_bytes(data[cursor..cursor + 8].try_into().unwrap());
            cursor += 8;
            let rel_len = u16::from_le_bytes(data[cursor..cursor + 2].try_into().unwrap()) as usize;
            cursor += 2;
            if cursor + rel_len + 4 > data.len() {
                return Err(VaultError::CorruptedHeader);
            }
            let relation = String::from_utf8_lossy(&data[cursor..cursor + rel_len]).into_owned();
            cursor += rel_len;
            let weight = f32::from_le_bytes(data[cursor..cursor + 4].try_into().unwrap());
            cursor += 4;
            synapses.push(CodexSynapse {
                target_id,
                relation,
                weight,
            });
        }

        if cursor + 4 > data.len() {
            return Err(VaultError::CorruptedHeader);
        }
        let body_len = u32::from_le_bytes(data[cursor..cursor + 4].try_into().unwrap()) as usize;
        cursor += 4;
        if cursor + body_len > data.len() {
            return Err(VaultError::CorruptedHeader);
        }
        let body = data[cursor..cursor + body_len].to_vec();

        Ok(Self {
            id,
            format,
            title,
            body,
            assets,
            synapses,
            created_at,
            updated_at,
            is_encrypted,
        })
    }
}

// =========================================================================
// 64 KiB VIRTUAL SECTOR (16×16 CACHE-TILED RS(255,223) + 3x TMR HEADER)
// =========================================================================

#[derive(Clone, Copy)]
struct SectorHeaderFields {
    sector_id: u32,
    generation: u64,
    flags: u32,
    data_len: usize,
    doc_id: u64,
    chunk_index: u32,
    salt: [u8; 16],
    nonce: [u8; 12],
    data_crc: u32,
}

impl SectorHeaderFields {
    fn parse_checked(hdr: &[u8]) -> Result<Self, VaultError> {
        if hdr.len() < SECTOR_HEADER_COPY_SIZE || &hdr[0..8] != SECTOR_MAGIC {
            return Err(VaultError::InvalidMagic);
        }
        let stored_crc = u32::from_le_bytes(hdr[72..76].try_into().unwrap());
        if stored_crc != crc32(&hdr[0..72]) {
            return Err(VaultError::CorruptedHeader);
        }

        let data_len = u32::from_le_bytes(hdr[24..28].try_into().unwrap()) as usize;
        if data_len > NET_SECTOR_DATA_CAPACITY {
            return Err(VaultError::CorruptedHeader);
        }

        let mut salt = [0u8; 16];
        salt.copy_from_slice(&hdr[40..56]);
        let mut nonce = [0u8; 12];
        nonce.copy_from_slice(&hdr[56..68]);

        Ok(Self {
            sector_id: u32::from_le_bytes(hdr[8..12].try_into().unwrap()),
            generation: u64::from_le_bytes(hdr[12..20].try_into().unwrap()),
            flags: u32::from_le_bytes(hdr[20..24].try_into().unwrap()),
            data_len,
            doc_id: u64::from_le_bytes(hdr[28..36].try_into().unwrap()),
            chunk_index: u32::from_le_bytes(hdr[36..40].try_into().unwrap()),
            salt,
            nonce,
            data_crc: u32::from_le_bytes(hdr[68..72].try_into().unwrap()),
        })
    }
}

#[derive(Clone)]
pub struct VirtualSector {
    pub sector_id: u32,
    pub generation: u64,
    pub flags: u32,
    pub data_len: u32,
    pub doc_id: u64,
    pub chunk_index: u32,
    pub salt: [u8; 16],
    pub nonce: [u8; 12],
    pub raw_data: Vec<u8>,
}

impl VirtualSector {
    pub fn new(sector_id: u32, generation: u64) -> Self {
        Self {
            sector_id,
            generation,
            flags: 0,
            data_len: 0,
            doc_id: 0,
            chunk_index: 0,
            salt: [0u8; 16],
            nonce: [0u8; 12],
            raw_data: Vec::new(),
        }
    }

    /// Packs into a caller-supplied 64 KiB buffer reusing a shared `ReedSolomon` codec.
    pub fn pack_into(
        &self,
        rs: &ReedSolomon,
        unpadded_scratch: &mut [u8; NET_SECTOR_DATA_CAPACITY],
        out_block: &mut [u8; SECTOR_SIZE],
    ) -> Result<(), VaultError> {
        if self.raw_data.len() > NET_SECTOR_DATA_CAPACITY {
            return Err(VaultError::CapacityExceeded);
        }

        out_block.fill(0);

        let mut hdr = [0u8; SECTOR_HEADER_COPY_SIZE];
        hdr[0..8].copy_from_slice(SECTOR_MAGIC);
        hdr[8..12].copy_from_slice(&self.sector_id.to_le_bytes());
        hdr[12..20].copy_from_slice(&self.generation.to_le_bytes());
        hdr[20..24].copy_from_slice(&self.flags.to_le_bytes());
        hdr[24..28].copy_from_slice(&(self.raw_data.len() as u32).to_le_bytes());
        hdr[28..36].copy_from_slice(&self.doc_id.to_le_bytes());
        hdr[36..40].copy_from_slice(&self.chunk_index.to_le_bytes());
        hdr[40..56].copy_from_slice(&self.salt);
        hdr[56..68].copy_from_slice(&self.nonce);
        hdr[68..72].copy_from_slice(&crc32(&self.raw_data).to_le_bytes());
        let h_crc = crc32(&hdr[0..72]);
        hdr[72..76].copy_from_slice(&h_crc.to_le_bytes());

        // 3× Triple Modular Redundancy copies inside the 256-byte sector header
        out_block[0..SECTOR_HEADER_COPY_SIZE].copy_from_slice(&hdr);
        out_block[SECTOR_HEADER_COPY_SIZE..SECTOR_HEADER_COPY_SIZE * 2].copy_from_slice(&hdr);
        out_block[SECTOR_HEADER_COPY_SIZE * 2..SECTOR_HEADER_COPY_SIZE * 3].copy_from_slice(&hdr);

        unpadded_scratch[..self.raw_data.len()].copy_from_slice(&self.raw_data);
        unpadded_scratch[self.raw_data.len()..].fill(0);

        let encoded_ecc = rs
            .encode(unpadded_scratch)
            .map_err(|e| VaultError::FecUncorrectable(format!("{e:?}")))?;

        // 16×16 cache-blocked rectangular interleaving across all 256 codewords:
        // disperses any contiguous 4,096-byte burst wipe to <= 16 byte errors per codeword
        // while keeping both source/destination tiles 100% resident in L1d cache.
        const TILE: usize = 16;
        let ecc_disk =
            &mut out_block[SECTOR_HEADER_SIZE..SECTOR_HEADER_SIZE + SECTOR_ECC_PAYLOAD_SIZE];
        let mut cw0 = 0usize;
        while cw0 < RS_CODEWORD_COUNT {
            let mut b0 = 0usize;
            while b0 < RS_CODEWORD_BYTES {
                let b_end = (b0 + TILE).min(RS_CODEWORD_BYTES);
                for dcw in 0..TILE {
                    let cw = cw0 + dcw;
                    let src_row = &encoded_ecc[cw * RS_CODEWORD_BYTES..cw * RS_CODEWORD_BYTES + b_end];
                    for byte_i in b0..b_end {
                        ecc_disk[byte_i * RS_CODEWORD_COUNT + cw] = src_row[byte_i];
                    }
                }
                b0 += TILE;
            }
            cw0 += TILE;
        }

        Ok(())
    }

    pub fn pack_to_bytes(&self) -> Result<Vec<u8>, VaultError> {
        let mut unpadded = [0u8; NET_SECTOR_DATA_CAPACITY];
        let mut block = vec![0u8; SECTOR_SIZE];
        let block_arr: &mut [u8; SECTOR_SIZE] = block.as_mut_slice().try_into().unwrap();
        self.pack_into(shared_rs(), &mut unpadded, block_arr)?;
        Ok(block)
    }

    /// Unpacks a 64 KiB sector reusing a shared `ReedSolomon` codec & deinterleave buffer.
    pub fn unpack_with(
        block: &[u8],
        rs: &ReedSolomon,
        deinterleaved: &mut [u8; SECTOR_ECC_PAYLOAD_SIZE],
    ) -> Result<Self, VaultError> {
        if block.len() != SECTOR_SIZE {
            return Err(VaultError::CorruptedHeader);
        }

        let h0 = &block[0..SECTOR_HEADER_COPY_SIZE];
        let h1 = &block[SECTOR_HEADER_COPY_SIZE..SECTOR_HEADER_COPY_SIZE * 2];
        let h2 = &block[SECTOR_HEADER_COPY_SIZE * 2..SECTOR_HEADER_COPY_SIZE * 3];

        let hdr = SectorHeaderFields::parse_checked(h0)
            .or_else(|_| SectorHeaderFields::parse_checked(h1))
            .or_else(|_| SectorHeaderFields::parse_checked(h2))
            .or_else(|_| {
                let mut voted = [0u8; SECTOR_HEADER_COPY_SIZE];
                for i in 0..SECTOR_HEADER_COPY_SIZE {
                    voted[i] = (h0[i] & h1[i]) | (h1[i] & h2[i]) | (h0[i] & h2[i]);
                }
                SectorHeaderFields::parse_checked(&voted)
            })?;

        const TILE: usize = 16;
        let ecc_disk = &block[SECTOR_HEADER_SIZE..SECTOR_HEADER_SIZE + SECTOR_ECC_PAYLOAD_SIZE];
        let mut b0 = 0usize;
        while b0 < RS_CODEWORD_BYTES {
            let b_end = (b0 + TILE).min(RS_CODEWORD_BYTES);
            let mut cw0 = 0usize;
            while cw0 < RS_CODEWORD_COUNT {
                for byte_i in b0..b_end {
                    let src_row = &ecc_disk[byte_i * RS_CODEWORD_COUNT + cw0..byte_i * RS_CODEWORD_COUNT + cw0 + TILE];
                    for (dcw, &val) in src_row.iter().enumerate() {
                        deinterleaved[(cw0 + dcw) * RS_CODEWORD_BYTES + byte_i] = val;
                    }
                }
                cw0 += TILE;
            }
            b0 += TILE;
        }

        let decoded = rs
            .decode(deinterleaved, NET_SECTOR_DATA_CAPACITY)
            .map_err(|e| VaultError::FecUncorrectable(format!("{e:?}")))?;

        let raw_data = decoded[..hdr.data_len].to_vec();
        if hdr.data_crc != crc32(&raw_data) {
            return Err(VaultError::CrcMismatch);
        }

        Ok(Self {
            sector_id: hdr.sector_id,
            generation: hdr.generation,
            flags: hdr.flags,
            data_len: hdr.data_len as u32,
            doc_id: hdr.doc_id,
            chunk_index: hdr.chunk_index,
            salt: hdr.salt,
            nonce: hdr.nonce,
            raw_data,
        })
    }

    pub fn unpack_from_bytes(block: &[u8]) -> Result<Self, VaultError> {
        let mut deinterleaved = [0u8; SECTOR_ECC_PAYLOAD_SIZE];
        Self::unpack_with(block, shared_rs(), &mut deinterleaved)
    }
}

// =========================================================================
// CRYPTO ENGINE (ARGON2ID + CHACHA20-POLY1305 AEAD WITH AAD BINDING)
// =========================================================================

pub struct VaultCrypto;

impl VaultCrypto {
    #[inline]
    pub fn build_aad(doc_id: u64, chunk_index: u32, generation: u64) -> [u8; 20] {
        let mut aad = [0u8; 20];
        aad[0..8].copy_from_slice(&doc_id.to_le_bytes());
        aad[8..12].copy_from_slice(&chunk_index.to_le_bytes());
        aad[12..20].copy_from_slice(&generation.to_le_bytes());
        aad
    }

    #[inline]
    pub fn sector_nonce(prefix: &[u8; 8], sector_id: u32) -> [u8; 12] {
        let mut nonce = [0u8; 12];
        nonce[0..8].copy_from_slice(prefix);
        nonce[8..12].copy_from_slice(&sector_id.to_le_bytes());
        nonce
    }

    pub fn derive_key(passphrase: &[u8], salt: &[u8; 16]) -> Result<SecretKeyGuard, VaultError> {
        let mut key = [0u8; 32];
        let argon2 = Argon2::default();
        let res = argon2.hash_password_into(passphrase, salt, &mut key);
        if res.is_err() {
            MemorySanctum::purge(&mut key);
            return Err(VaultError::CryptoError);
        }
        let guard = SecretKeyGuard::new(key);
        MemorySanctum::purge(&mut key);
        Ok(guard)
    }

    pub fn encrypt(
        data: &[u8],
        key_bytes: &[u8; 32],
        nonce_bytes: &[u8; 12],
        aad: &[u8],
    ) -> Result<Vec<u8>, VaultError> {
        let key = Key::from(*key_bytes);
        let cipher = ChaCha20Poly1305::new(&key);
        let nonce = Nonce::from(*nonce_bytes);
        cipher
            .encrypt(&nonce, Payload { msg: data, aad })
            .map_err(|_| VaultError::CryptoError)
    }

    pub fn decrypt(
        data: &[u8],
        key_bytes: &[u8; 32],
        nonce_bytes: &[u8; 12],
        aad: &[u8],
    ) -> Result<Vec<u8>, VaultError> {
        let key = Key::from(*key_bytes);
        let cipher = ChaCha20Poly1305::new(&key);
        let nonce = Nonce::from(*nonce_bytes);
        cipher
            .decrypt(&nonce, Payload { msg: data, aad })
            .map_err(|_| VaultError::CryptoError)
    }

    pub fn mint_master_verifier(key_bytes: &[u8; 32]) -> Result<[u8; 32], VaultError> {
        let ct = Self::encrypt(
            b"TSCR_MASTER_2098",
            key_bytes,
            &[0u8; 12],
            b"TSCR_MASTER_VERIFIER",
        )?;
        let out: [u8; 32] = ct.try_into().map_err(|_| VaultError::CryptoError)?;
        Ok(out)
    }

    pub fn check_master_verifier(verifier: &[u8; 32], key_bytes: &[u8; 32]) -> bool {
        if *verifier == [0u8; 32] {
            return true;
        }
        Self::decrypt(verifier, key_bytes, &[0u8; 12], b"TSCR_MASTER_VERIFIER")
            .is_ok_and(|pt| pt.as_slice() == b"TSCR_MASTER_2098")
    }
}

// =========================================================================
// MASTER VAULT TRAILER FOOTER (128 BYTES, v2)
// =========================================================================

#[derive(Debug, Clone)]
pub struct VaultTrailer {
    pub pe_size: u64,
    pub total_sectors: u32,
    pub superblock_start: u32,
    pub superblock_sectors: u32,
    pub generation: u64,
    pub vault_salt: [u8; 16],
    pub save_nonce_prefix: [u8; 8],
    pub master_crc: u32,
}

impl VaultTrailer {
    pub fn serialize(&self) -> [u8; TRAILER_SIZE] {
        let mut buf = [0u8; TRAILER_SIZE];
        buf[0..13].copy_from_slice(TRAILER_MAGIC);
        buf[16..24].copy_from_slice(&self.pe_size.to_le_bytes());
        buf[24..28].copy_from_slice(&self.total_sectors.to_le_bytes());
        buf[28..32].copy_from_slice(&self.superblock_start.to_le_bytes());
        buf[32..36].copy_from_slice(&self.superblock_sectors.to_le_bytes());
        buf[36..44].copy_from_slice(&self.generation.to_le_bytes());
        buf[44..60].copy_from_slice(&self.vault_salt);
        buf[60..68].copy_from_slice(&self.save_nonce_prefix);
        buf[68..72].copy_from_slice(&self.master_crc.to_le_bytes());

        buf[TRAILER_SIZE - 16..TRAILER_SIZE].copy_from_slice(TRAILER_END_SIGIL);
        let crc = crc32(&buf[0..TRAILER_SIZE - 20]);
        buf[TRAILER_SIZE - 20..TRAILER_SIZE - 16].copy_from_slice(&crc.to_le_bytes());
        buf
    }

    pub fn parse(buf: &[u8]) -> Result<Self, VaultError> {
        if buf.len() != TRAILER_SIZE {
            return Err(VaultError::CorruptedHeader);
        }
        if &buf[0..13] != TRAILER_MAGIC
            || &buf[TRAILER_SIZE - 16..TRAILER_SIZE] != TRAILER_END_SIGIL
        {
            return Err(VaultError::InvalidMagic);
        }

        let stored_crc = u32::from_le_bytes(
            buf[TRAILER_SIZE - 20..TRAILER_SIZE - 16]
                .try_into()
                .unwrap(),
        );
        if stored_crc != crc32(&buf[0..TRAILER_SIZE - 20]) {
            return Err(VaultError::CrcMismatch);
        }

        let mut vault_salt = [0u8; 16];
        vault_salt.copy_from_slice(&buf[44..60]);
        let mut save_nonce_prefix = [0u8; 8];
        save_nonce_prefix.copy_from_slice(&buf[60..68]);

        Ok(Self {
            pe_size: u64::from_le_bytes(buf[16..24].try_into().unwrap()),
            total_sectors: u32::from_le_bytes(buf[24..28].try_into().unwrap()),
            superblock_start: u32::from_le_bytes(buf[28..32].try_into().unwrap()),
            superblock_sectors: u32::from_le_bytes(buf[32..36].try_into().unwrap()),
            generation: u64::from_le_bytes(buf[36..44].try_into().unwrap()),
            vault_salt,
            save_nonce_prefix,
            master_crc: u32::from_le_bytes(buf[68..72].try_into().unwrap()),
        })
    }
}

// =========================================================================
// STRIPPED CATALOG INDEX (SUPERBLOCK + IN-MEMORY SQLITE WINDOW)
// =========================================================================

#[derive(Debug, Clone)]
pub struct CatalogEntry {
    pub id: u64,
    pub format: DocumentFormat,
    pub title: String,
    pub is_encrypted: bool,
    pub start_sector: u32,
    pub sector_count: u32,
    pub byte_len: u64,
    pub created_at: u64,
    pub updated_at: u64,
    pub salt: [u8; 16],
}

#[derive(Debug, Clone)]
pub struct CatalogRow {
    pub id: u64,
    pub title: String,
    pub format: DocumentFormat,
    pub is_encrypted: bool,
    pub lock_badge: String,
    pub start_sector: u32,
    pub sector_count: u32,
    pub byte_len: u64,
    pub is_pending: bool,
}

fn encode_catalog_bytes(entries: &[CatalogEntry]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + entries.len() * 64);
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for e in entries {
        out.extend_from_slice(&e.id.to_le_bytes());
        out.push(e.format.to_u8());
        out.push(if e.is_encrypted { 1 } else { 0 });
        out.extend_from_slice(&e.start_sector.to_le_bytes());
        out.extend_from_slice(&e.sector_count.to_le_bytes());
        out.extend_from_slice(&e.byte_len.to_le_bytes());
        out.extend_from_slice(&e.created_at.to_le_bytes());
        out.extend_from_slice(&e.updated_at.to_le_bytes());
        out.extend_from_slice(&e.salt);
        let tb = e.title.as_bytes();
        out.extend_from_slice(&(tb.len() as u16).to_le_bytes());
        out.extend_from_slice(tb);
    }
    out
}

fn decode_catalog_bytes(data: &[u8]) -> Result<Vec<CatalogEntry>, VaultError> {
    if data.len() < 4 {
        return Err(VaultError::CorruptedHeader);
    }
    let count = u32::from_le_bytes(data[0..4].try_into().unwrap()) as usize;
    let mut cursor = 4usize;
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        if cursor + 60 > data.len() {
            return Err(VaultError::CorruptedHeader);
        }
        let id = u64::from_le_bytes(data[cursor..cursor + 8].try_into().unwrap());
        cursor += 8;
        let format = DocumentFormat::from_u8(data[cursor]);
        cursor += 1;
        let is_encrypted = data[cursor] != 0;
        cursor += 1;
        let start_sector = u32::from_le_bytes(data[cursor..cursor + 4].try_into().unwrap());
        cursor += 4;
        let sector_count = u32::from_le_bytes(data[cursor..cursor + 4].try_into().unwrap());
        cursor += 4;
        let byte_len = u64::from_le_bytes(data[cursor..cursor + 8].try_into().unwrap());
        cursor += 8;
        let created_at = u64::from_le_bytes(data[cursor..cursor + 8].try_into().unwrap());
        cursor += 8;
        let updated_at = u64::from_le_bytes(data[cursor..cursor + 8].try_into().unwrap());
        cursor += 8;
        let mut salt = [0u8; 16];
        salt.copy_from_slice(&data[cursor..cursor + 16]);
        cursor += 16;
        let tlen = u16::from_le_bytes(data[cursor..cursor + 2].try_into().unwrap()) as usize;
        cursor += 2;
        if cursor + tlen > data.len() {
            return Err(VaultError::CorruptedHeader);
        }
        let title = String::from_utf8_lossy(&data[cursor..cursor + tlen]).into_owned();
        cursor += tlen;

        entries.push(CatalogEntry {
            id,
            format,
            title,
            is_encrypted,
            start_sector,
            sector_count,
            byte_len,
            created_at,
            updated_at,
            salt,
        });
    }
    Ok(entries)
}

fn init_catalog_db() -> Result<Connection, VaultError> {
    let conn = Connection::open_in_memory()?;
    conn.execute_batch(
        "CREATE TABLE codex_catalog (
            id           INTEGER PRIMARY KEY,
            title        TEXT NOT NULL,
            format       INTEGER NOT NULL,
            is_encrypted INTEGER NOT NULL,
            lock_badge   TEXT NOT NULL,
            start_sector INTEGER NOT NULL,
            sector_count INTEGER NOT NULL,
            byte_len     INTEGER NOT NULL,
            created_at   INTEGER NOT NULL,
            updated_at   INTEGER NOT NULL,
            salt         BLOB NOT NULL,
            is_pending   INTEGER NOT NULL
        );",
    )?;
    Ok(conn)
}

fn upsert_catalog_row(
    conn: &Connection,
    entry: &CatalogEntry,
    is_pending: bool,
) -> Result<(), VaultError> {
    let badge = if entry.is_encrypted { "[LOCKED]" } else { "" };
    conn.execute(
        "INSERT OR REPLACE INTO codex_catalog
         (id, title, format, is_encrypted, lock_badge, start_sector, sector_count, byte_len, created_at, updated_at, salt, is_pending)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            entry.id as i64,
            entry.title,
            entry.format.to_u8() as i64,
            if entry.is_encrypted { 1i64 } else { 0i64 },
            badge,
            entry.start_sector as i64,
            entry.sector_count as i64,
            entry.byte_len as i64,
            entry.created_at as i64,
            entry.updated_at as i64,
            entry.salt.as_slice(),
            if is_pending { 1i64 } else { 0i64 },
        ],
    )?;
    Ok(())
}

fn map_catalog_row(r: &Row<'_>) -> rusqlite::Result<CatalogRow> {
    Ok(CatalogRow {
        id: r.get::<_, i64>(0)? as u64,
        title: r.get(1)?,
        format: DocumentFormat::from_u8(r.get::<_, i64>(2)? as u8),
        is_encrypted: r.get::<_, i64>(3)? != 0,
        lock_badge: r.get(4)?,
        start_sector: r.get::<_, i64>(5)? as u32,
        sector_count: r.get::<_, i64>(6)? as u32,
        byte_len: r.get::<_, i64>(7)? as u64,
        is_pending: r.get::<_, i64>(8)? != 0,
    })
}

fn map_catalog_entry(r: &Row<'_>) -> rusqlite::Result<CatalogEntry> {
    let salt_blob: Vec<u8> = r.get(9)?;
    let mut salt = [0u8; 16];
    if salt_blob.len() == 16 {
        salt.copy_from_slice(&salt_blob);
    }
    Ok(CatalogEntry {
        id: r.get::<_, i64>(0)? as u64,
        title: r.get(1)?,
        format: DocumentFormat::from_u8(r.get::<_, i64>(2)? as u8),
        is_encrypted: r.get::<_, i64>(3)? != 0,
        start_sector: r.get::<_, i64>(4)? as u32,
        sector_count: r.get::<_, i64>(5)? as u32,
        byte_len: r.get::<_, i64>(6)? as u64,
        created_at: r.get::<_, i64>(7)? as u64,
        updated_at: r.get::<_, i64>(8)? as u64,
        salt,
    })
}

#[inline]
pub fn sibling_path(base: &Path, suffix: &str) -> PathBuf {
    let mut s = OsString::from(base.as_os_str());
    s.push(suffix);
    PathBuf::from(s)
}

// =========================================================================
// CODEX VAULT ENGINE (8 GiB CATALOG-INDEXED STREAMING)
// =========================================================================

pub struct CodexVault {
    pub pe_size: u64,
    pub generation: u64,
    pub total_sectors: u32,
    pub vault_salt: [u8; 16],
    pub save_nonce_prefix: [u8; 8],
    pub catalog_db: Connection,
    pub pending_docs: Vec<CodexDocument>,
    pub pending_masked: bool,
    pub sanctum: MemorySanctum,
}

impl CodexVault {
    pub fn new_empty(pe_size: u64) -> Result<Self, VaultError> {
        let mut vault_salt = [0u8; 16];
        let _ = fill_csprng(&mut vault_salt);
        let mut save_nonce_prefix = [0u8; 8];
        let _ = fill_csprng(&mut save_nonce_prefix);

        Ok(Self {
            pe_size,
            generation: 1,
            total_sectors: 0,
            vault_salt,
            save_nonce_prefix,
            catalog_db: init_catalog_db()?,
            pending_docs: Vec::new(),
            pending_masked: false,
            sanctum: MemorySanctum::new(),
        })
    }

    pub fn mask_pending_documents(&mut self) {
        if self.pending_masked {
            return;
        }
        for doc in &mut self.pending_docs {
            self.sanctum.mask(&mut doc.body);
        }
        self.pending_masked = true;
    }

    pub fn unmask_pending_documents(&mut self) {
        if !self.pending_masked {
            return;
        }
        for doc in &mut self.pending_docs {
            self.sanctum.unmask(&mut doc.body);
        }
        self.pending_masked = false;
    }

    pub fn stage_document(&mut self, doc: CodexDocument) -> Result<(), VaultError> {
        if self.pending_masked {
            self.unmask_pending_documents();
        }
        let est_bytes = (doc.body.len() + doc.title.len() + 64) as u64;
        let entry = CatalogEntry {
            id: doc.id,
            format: doc.format,
            title: doc.title.clone(),
            is_encrypted: doc.is_encrypted,
            start_sector: 0,
            sector_count: 0,
            byte_len: est_bytes,
            created_at: doc.created_at,
            updated_at: doc.updated_at,
            salt: [0u8; 16],
        };
        upsert_catalog_row(&self.catalog_db, &entry, true)?;

        if let Some(slot) = self.pending_docs.iter_mut().find(|d| d.id == doc.id) {
            *slot = doc;
        } else {
            self.pending_docs.push(doc);
        }
        Ok(())
    }

    pub fn remove_document(&mut self, doc_id: u64) -> Result<(), VaultError> {
        self.pending_docs.retain(|d| d.id != doc_id);
        self.catalog_db.execute(
            "DELETE FROM codex_catalog WHERE id = ?1",
            params![doc_id as i64],
        )?;
        Ok(())
    }

    pub fn query_catalog(&self, title_filter: Option<&str>) -> Result<Vec<CatalogRow>, VaultError> {
        let mut rows = Vec::new();
        if let Some(filter) = title_filter {
            let pattern = format!("%{filter}%");
            let mut stmt = self.catalog_db.prepare(
                "SELECT id, title, format, is_encrypted, lock_badge, start_sector, sector_count, byte_len, is_pending
                 FROM codex_catalog WHERE title LIKE ?1 ORDER BY id ASC",
            )?;
            let iter = stmt.query_map(params![pattern], map_catalog_row)?;
            for item in iter {
                rows.push(item?);
            }
        } else {
            let mut stmt = self.catalog_db.prepare(
                "SELECT id, title, format, is_encrypted, lock_badge, start_sector, sector_count, byte_len, is_pending
                 FROM codex_catalog ORDER BY id ASC",
            )?;
            let iter = stmt.query_map([], map_catalog_row)?;
            for item in iter {
                rows.push(item?);
            }
        }
        Ok(rows)
    }

    /// Returns `(is_encrypted, entry_salt)` for a committed catalog entry in O(1).
    pub fn document_header_meta(&self, doc_id: u64) -> Result<(bool, [u8; 16]), VaultError> {
        self.catalog_db
            .query_row(
                "SELECT is_encrypted, salt FROM codex_catalog WHERE id = ?1 AND is_pending = 0",
                params![doc_id as i64],
                |r| {
                    let enc: i64 = r.get(0)?;
                    let salt_blob: Vec<u8> = r.get(1)?;
                    let mut s = [0u8; 16];
                    if salt_blob.len() == 16 {
                        s.copy_from_slice(&salt_blob);
                    }
                    Ok((enc != 0, s))
                },
            )
            .map_err(|_| VaultError::NotFound)
    }

    /// Catalog-Indexed Lazy Mount: reads ONLY the 128-byte trailer + Superblock catalog sectors.
    pub fn mount_from_exe(exe_path: &Path) -> Result<Self, VaultError> {
        if !CitadelSentinel::audit_host() {
            CitadelSentinel::tripwire_abort();
        }

        Self::reconcile_shadow_artifacts(exe_path);

        let mut file = File::open(exe_path)?;
        let file_len = file.metadata()?.len();
        if file_len < TRAILER_SIZE as u64 {
            return Self::new_empty(file_len);
        }

        file.seek(SeekFrom::End(-(TRAILER_SIZE as i64)))?;
        let mut trailer_buf = [0u8; TRAILER_SIZE];
        file.read_exact(&mut trailer_buf)?;

        let trailer = match VaultTrailer::parse(&trailer_buf) {
            Ok(t) => t,
            Err(_) => return Self::new_empty(file_len),
        };

        if trailer.total_sectors > MAX_SECTORS
            || trailer
                .superblock_start
                .saturating_add(trailer.superblock_sectors)
                > trailer.total_sectors
        {
            return Err(VaultError::CorruptedHeader);
        }

        let sb_offset = trailer
            .pe_size
            .checked_add(trailer.superblock_start as u64 * SECTOR_SIZE as u64)
            .ok_or(VaultError::CapacityExceeded)?;
        file.seek(SeekFrom::Start(sb_offset))?;

        let rs = shared_rs();
        let mut deinterleaved = [0u8; SECTOR_ECC_PAYLOAD_SIZE];
        let mut sector_buf = [0u8; SECTOR_SIZE];
        let mut catalog_bytes =
            Vec::with_capacity(trailer.superblock_sectors as usize * NET_SECTOR_DATA_CAPACITY);

        for idx in 0..trailer.superblock_sectors {
            file.read_exact(&mut sector_buf)?;
            let sec = VirtualSector::unpack_with(&sector_buf, rs, &mut deinterleaved)?;
            if (sec.flags & FLAG_SUPERBLOCK) == 0 || sec.chunk_index != idx {
                return Err(VaultError::CorruptedHeader);
            }
            catalog_bytes.extend_from_slice(&sec.raw_data);
        }

        if crc32(&catalog_bytes) != trailer.master_crc {
            return Err(VaultError::CrcMismatch);
        }

        let entries = decode_catalog_bytes(&catalog_bytes)?;
        let catalog_db = init_catalog_db()?;
        for entry in &entries {
            upsert_catalog_row(&catalog_db, entry, false)?;
        }

        Ok(Self {
            pe_size: trailer.pe_size,
            generation: trailer.generation,
            total_sectors: trailer.total_sectors,
            vault_salt: trailer.vault_salt,
            save_nonce_prefix: trailer.save_nonce_prefix,
            catalog_db,
            pending_docs: Vec::new(),
            pending_masked: false,
            sanctum: MemorySanctum::new(),
        })
    }

    /// Lazy O(doc_sectors) read using a caller-supplied pre-derived key (skips Argon2id).
    pub fn read_document_with_key(
        &mut self,
        exe_path: &Path,
        doc_id: u64,
        key_guard: Option<&SecretKeyGuard>,
    ) -> Result<CodexDocument, VaultError> {
        self.read_document_internal(exe_path, doc_id, None, key_guard)
    }

    /// Lazy O(doc_sectors) read: unpacks ONLY the sectors belonging to `doc_id`.
    pub fn read_document(
        &mut self,
        exe_path: &Path,
        doc_id: u64,
        passphrase: Option<&str>,
    ) -> Result<CodexDocument, VaultError> {
        self.read_document_internal(exe_path, doc_id, passphrase, None)
    }

    fn read_document_internal(
        &mut self,
        exe_path: &Path,
        doc_id: u64,
        passphrase: Option<&str>,
        prederived_key: Option<&SecretKeyGuard>,
    ) -> Result<CodexDocument, VaultError> {
        if self.pending_masked {
            self.unmask_pending_documents();
        }
        if let Some(doc) = self.pending_docs.iter().find(|d| d.id == doc_id) {
            return Ok(doc.clone());
        }

        let (is_encrypted, start_sector, sector_count, byte_len, entry_salt): (
            bool,
            u32,
            u32,
            u64,
            [u8; 16],
        ) = self
            .catalog_db
            .query_row(
                "SELECT is_encrypted, start_sector, sector_count, byte_len, salt
                 FROM codex_catalog WHERE id = ?1 AND is_pending = 0",
                params![doc_id as i64],
                |r| {
                    let enc: i64 = r.get(0)?;
                    let st: i64 = r.get(1)?;
                    let cnt: i64 = r.get(2)?;
                    let bl: i64 = r.get(3)?;
                    let salt_blob: Vec<u8> = r.get(4)?;
                    let mut s = [0u8; 16];
                    if salt_blob.len() == 16 {
                        s.copy_from_slice(&salt_blob);
                    }
                    Ok((enc != 0, st as u32, cnt as u32, bl as u64, s))
                },
            )
            .map_err(|_| VaultError::NotFound)?;

        if sector_count == 0 {
            return Err(VaultError::CorruptedHeader);
        }

        let derived_guard;
        let cipher: Option<ChaCha20Poly1305> = if is_encrypted {
            let key_bytes: &[u8; 32] = if let Some(k) = prederived_key {
                k.as_bytes()
            } else {
                let pass = passphrase.ok_or(VaultError::TombLocked)?;
                derived_guard = VaultCrypto::derive_key(pass.as_bytes(), &entry_salt)?;
                derived_guard.as_bytes()
            };
            Some(ChaCha20Poly1305::new(&Key::from(*key_bytes)))
        } else {
            None
        };

        let mut file = File::open(exe_path)?;
        let start_offset = self
            .pe_size
            .checked_add(start_sector as u64 * SECTOR_SIZE as u64)
            .ok_or(VaultError::CapacityExceeded)?;
        file.seek(SeekFrom::Start(start_offset))?;

        let rs = shared_rs();
        let mut deinterleaved = [0u8; SECTOR_ECC_PAYLOAD_SIZE];
        let mut sector_buf = [0u8; SECTOR_SIZE];
        let mut assembled = Vec::with_capacity(byte_len as usize);

        for chunk_i in 0..sector_count {
            file.read_exact(&mut sector_buf)?;
            let sec = VirtualSector::unpack_with(&sector_buf, rs, &mut deinterleaved)?;
            if sec.doc_id != doc_id || sec.chunk_index != chunk_i {
                return Err(VaultError::CorruptedHeader);
            }
            if let Some(ref c) = cipher {
                if (sec.flags & FLAG_ENCRYPTED) == 0 {
                    return Err(VaultError::CorruptedHeader);
                }
                let aad = VaultCrypto::build_aad(sec.doc_id, sec.chunk_index, sec.generation);
                let nonce = Nonce::from(sec.nonce);
                let plain_chunk = c
                    .decrypt(
                        &nonce,
                        Payload {
                            msg: &sec.raw_data,
                            aad: &aad,
                        },
                    )
                    .map_err(|_| VaultError::CryptoError)?;
                assembled.extend_from_slice(&plain_chunk);
            } else {
                assembled.extend_from_slice(&sec.raw_data);
            }
        }

        CodexDocument::deserialize(&assembled)
    }

    /// Streaming 8 GiB Atomic Shadow-Swap Seal using a caller-supplied `(salt, key)` pair.
    pub fn seal_to_exe_with_key(
        &mut self,
        exe_path: &Path,
        new_salt: [u8; 16],
        prederived_key: Option<&SecretKeyGuard>,
    ) -> Result<(), VaultError> {
        self.seal_to_exe_internal(exe_path, None, Some((new_salt, prederived_key)))
    }

    /// Streaming 8 GiB Atomic Shadow-Swap Seal.
    pub fn seal_to_exe(
        &mut self,
        exe_path: &Path,
        passphrase: Option<&str>,
    ) -> Result<(), VaultError> {
        self.seal_to_exe_internal(exe_path, passphrase, None)
    }

    fn seal_to_exe_internal(
        &mut self,
        exe_path: &Path,
        passphrase: Option<&str>,
        precomputed: Option<([u8; 16], Option<&SecretKeyGuard>)>,
    ) -> Result<(), VaultError> {
        if !CitadelSentinel::audit_host() {
            CitadelSentinel::tripwire_abort();
        }
        if self.pending_masked {
            self.unmask_pending_documents();
        }

        let stage_path = sibling_path(exe_path, ".stage");
        #[cfg(windows)]
        let tomb_path = sibling_path(exe_path, ".tomb");

        let mut new_nonce_prefix = [0u8; 8];
        fill_csprng(&mut new_nonce_prefix).map_err(|_| VaultError::CryptoError)?;

        let needs_key = self.pending_docs.iter().any(|d| d.is_encrypted);
        let derived_guard;
        let (new_salt, active_cipher): ([u8; 16], Option<ChaCha20Poly1305>) =
            if let Some((salt, opt_key)) = precomputed {
                if needs_key {
                    let k = opt_key.ok_or(VaultError::TombLocked)?;
                    (salt, Some(ChaCha20Poly1305::new(&Key::from(*k.as_bytes()))))
                } else {
                    (salt, None)
                }
            } else {
                let mut salt = [0u8; 16];
                fill_csprng(&mut salt).map_err(|_| VaultError::CryptoError)?;
                if needs_key {
                    let pass = passphrase.ok_or(VaultError::TombLocked)?;
                    derived_guard = VaultCrypto::derive_key(pass.as_bytes(), &salt)?;
                    (
                        salt,
                        Some(ChaCha20Poly1305::new(&Key::from(*derived_guard.as_bytes()))),
                    )
                } else {
                    (salt, None)
                }
            };

        self.generation += 1;

        let mut src_file = File::open(exe_path)?;
        let mut stage_file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&stage_path)?;

        // 1. Stream host executable prefix (0..pe_size)
        let mut copy_buf = vec![0u8; SECTOR_SIZE];
        let mut bytes_left = self.pe_size;
        src_file.seek(SeekFrom::Start(0))?;
        while bytes_left > 0 {
            let to_read = bytes_left.min(copy_buf.len() as u64) as usize;
            src_file.read_exact(&mut copy_buf[..to_read])?;
            stage_file.write_all(&copy_buf[..to_read])?;
            bytes_left -= to_read as u64;
        }

        // 2. Collect surviving committed catalog entries
        let mut committed_entries: Vec<CatalogEntry> = Vec::new();
        {
            let mut stmt = self.catalog_db.prepare(
                "SELECT id, title, format, is_encrypted, start_sector, sector_count, byte_len, created_at, updated_at, salt
                 FROM codex_catalog WHERE is_pending = 0 ORDER BY id ASC",
            )?;
            let iter = stmt.query_map([], map_catalog_entry)?;
            for item in iter {
                committed_entries.push(item?);
            }
        }

        let rs = shared_rs();
        let mut unpadded_scratch = [0u8; NET_SECTOR_DATA_CAPACITY];
        let mut out_block = [0u8; SECTOR_SIZE];
        let mut sector_id = 0u32;
        let mut new_entries: Vec<CatalogEntry> =
            Vec::with_capacity(committed_entries.len() + self.pending_docs.len());

        // 3. Stream surviving committed documents verbatim
        for mut entry in committed_entries {
            let new_start = sector_id;
            let src_offset = self
                .pe_size
                .checked_add(entry.start_sector as u64 * SECTOR_SIZE as u64)
                .ok_or(VaultError::CapacityExceeded)?;
            src_file.seek(SeekFrom::Start(src_offset))?;

            for _ in 0..entry.sector_count {
                if sector_id >= MAX_SECTORS {
                    drop(stage_file);
                    let _ = std::fs::remove_file(&stage_path);
                    return Err(VaultError::CapacityExceeded);
                }
                src_file.read_exact(&mut copy_buf)?;
                stage_file.write_all(&copy_buf)?;
                sector_id += 1;
            }
            entry.start_sector = new_start;
            new_entries.push(entry);
        }

        // 4. Pack and stream staged/updated documents across multi-sector chunks
        let mut reusable_sec = VirtualSector::new(0, self.generation);
        for doc in &self.pending_docs {
            let serialized = doc.serialize();
            let chunk_cap = if doc.is_encrypted {
                MAX_ENCRYPTED_CHUNK_PLAIN
            } else {
                NET_SECTOR_DATA_CAPACITY
            };
            let start_sec = sector_id;
            let total_chunks = serialized.len().max(1).div_ceil(chunk_cap);

            for (chunk_idx, chunk) in serialized.chunks(chunk_cap).enumerate() {
                if sector_id >= MAX_SECTORS {
                    drop(stage_file);
                    let _ = std::fs::remove_file(&stage_path);
                    return Err(VaultError::CapacityExceeded);
                }
                reusable_sec.sector_id = sector_id;
                reusable_sec.generation = self.generation;
                reusable_sec.doc_id = doc.id;
                reusable_sec.chunk_index = chunk_idx as u32;
                reusable_sec.raw_data.clear();

                if doc.is_encrypted {
                    let c = active_cipher.as_ref().ok_or(VaultError::TombLocked)?;
                    reusable_sec.flags = FLAG_ENCRYPTED;
                    reusable_sec.salt = new_salt;
                    reusable_sec.nonce = VaultCrypto::sector_nonce(&new_nonce_prefix, sector_id);
                    let aad = VaultCrypto::build_aad(
                        doc.id,
                        reusable_sec.chunk_index,
                        self.generation,
                    );
                    let nonce = Nonce::from(reusable_sec.nonce);
                    reusable_sec.raw_data = c
                        .encrypt(&nonce, Payload { msg: chunk, aad: &aad })
                        .map_err(|_| VaultError::CryptoError)?;
                } else {
                    reusable_sec.flags = 0;
                    reusable_sec.salt = [0u8; 16];
                    reusable_sec.nonce = [0u8; 12];
                    reusable_sec.raw_data.extend_from_slice(chunk);
                }

                reusable_sec.pack_into(rs, &mut unpadded_scratch, &mut out_block)?;
                stage_file.write_all(&out_block)?;
                sector_id += 1;
            }

            if total_chunks == 0 {
                return Err(VaultError::CorruptedHeader);
            }

            new_entries.push(CatalogEntry {
                id: doc.id,
                format: doc.format,
                title: doc.title.clone(),
                is_encrypted: doc.is_encrypted,
                start_sector: start_sec,
                sector_count: sector_id - start_sec,
                byte_len: serialized.len() as u64,
                created_at: doc.created_at,
                updated_at: doc.updated_at,
                salt: if doc.is_encrypted {
                    new_salt
                } else {
                    [0u8; 16]
                },
            });
        }

        // 5. Write Superblock catalog sectors
        new_entries.sort_by_key(|e| e.id);
        let catalog_bytes = encode_catalog_bytes(&new_entries);
        let master_crc = crc32(&catalog_bytes);
        let superblock_start = sector_id;

        for (sb_idx, sb_chunk) in catalog_bytes.chunks(NET_SECTOR_DATA_CAPACITY).enumerate() {
            if sector_id >= MAX_SECTORS {
                drop(stage_file);
                let _ = std::fs::remove_file(&stage_path);
                return Err(VaultError::CapacityExceeded);
            }
            reusable_sec.sector_id = sector_id;
            reusable_sec.generation = self.generation;
            reusable_sec.flags = FLAG_SUPERBLOCK;
            reusable_sec.doc_id = 0;
            reusable_sec.chunk_index = sb_idx as u32;
            reusable_sec.salt = [0u8; 16];
            reusable_sec.nonce = [0u8; 12];
            reusable_sec.raw_data.clear();
            reusable_sec.raw_data.extend_from_slice(sb_chunk);
            reusable_sec.pack_into(rs, &mut unpadded_scratch, &mut out_block)?;
            stage_file.write_all(&out_block)?;
            sector_id += 1;
        }
        let superblock_sectors = sector_id - superblock_start;

        // 6. Write 128-byte v2 Trailer and fsync
        let trailer = VaultTrailer {
            pe_size: self.pe_size,
            total_sectors: sector_id,
            superblock_start,
            superblock_sectors,
            generation: self.generation,
            vault_salt: new_salt,
            save_nonce_prefix: new_nonce_prefix,
            master_crc,
        };
        stage_file.write_all(&trailer.serialize())?;
        stage_file.sync_all()?;
        drop(stage_file);
        drop(src_file);

        // 7. Atomic Shadow-Swap
        #[cfg(windows)]
        {
            let _ = std::fs::remove_file(&tomb_path);
            std::fs::rename(exe_path, &tomb_path)?;
            std::fs::rename(&stage_path, exe_path)?;
            let _ = std::fs::remove_file(&tomb_path);
        }

        #[cfg(not(windows))]
        {
            std::fs::rename(&stage_path, exe_path)?;
        }

        // 8. Refresh in-memory SQLite catalog to match committed state
        self.catalog_db.execute("DELETE FROM codex_catalog", [])?;
        for entry in &new_entries {
            upsert_catalog_row(&self.catalog_db, entry, false)?;
        }
        self.pending_docs.clear();
        self.total_sectors = sector_id;
        self.vault_salt = new_salt;
        self.save_nonce_prefix = new_nonce_prefix;

        Ok(())
    }

    pub fn reconcile_shadow_artifacts(exe_path: &Path) {
        let stage_path = sibling_path(exe_path, ".stage");
        let tomb_path = sibling_path(exe_path, ".tomb");

        if !exe_path.exists() && tomb_path.exists() {
            let _ = std::fs::rename(&tomb_path, exe_path);
        }

        if stage_path.exists() {
            if let Ok(mut f) = File::open(&stage_path) {
                if let Ok(len) = f.metadata().map(|m| m.len()) {
                    if len >= TRAILER_SIZE as u64 {
                        let _ = f.seek(SeekFrom::End(-(TRAILER_SIZE as i64)));
                        let mut buf = [0u8; TRAILER_SIZE];
                        if f.read_exact(&mut buf).is_ok() && VaultTrailer::parse(&buf).is_ok() {
                            drop(f);
                            let _ = std::fs::rename(&stage_path, exe_path);
                        }
                    }
                }
            }
            let _ = std::fs::remove_file(&stage_path);
        }

        let _ = std::fs::remove_file(&tomb_path);
    }
}
//! Pure-Rust ZIP Reader & Writer over `miniz_oxide` 0.9.1
//! - Reader parses EOCD + Central Directory as source of truth (handles bit-3 Data Descriptors).
//! - Writer supports Stored (Method 0, zero extra bytes for ODT `mimetype` at offset 38)
//!   and raw DEFLATE (Method 8).

use super::CodecError;
use crate::nodes::vault::crc32;
use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::decompress_to_vec_with_limit;

const LFH_SIG: u32 = 0x0403_4B50;
const CDH_SIG: u32 = 0x0201_4B50;
const EOCD_SIG: u32 = 0x0605_4B50;

#[derive(Debug, Clone)]
pub struct ZipEntryMeta {
    pub name: String,
    pub method: u16,
    pub crc32: u32,
    pub compressed_size: usize,
    pub uncompressed_size: usize,
    pub local_header_offset: usize,
}

pub struct ZipArchive<'a> {
    data: &'a [u8],
    entries: Vec<ZipEntryMeta>,
}

impl<'a> ZipArchive<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self, CodecError> {
        if data.len() < 22 {
            return Err(CodecError::Zip("File too small to be a ZIP archive"));
        }

        let search_start = data.len().saturating_sub(22 + 65_535);
        let mut eocd_off = None;
        for i in (search_start..=data.len() - 22).rev() {
            if u32::from_le_bytes(data[i..i + 4].try_into().unwrap()) == EOCD_SIG {
                let comment_len =
                    u16::from_le_bytes(data[i + 20..i + 22].try_into().unwrap()) as usize;
                if i + 22 + comment_len == data.len() {
                    eocd_off = Some(i);
                    break;
                }
            }
        }
        let eocd = eocd_off.ok_or(CodecError::Zip("Missing EOCD signature"))?;

        let total_entries =
            u16::from_le_bytes(data[eocd + 10..eocd + 12].try_into().unwrap()) as usize;
        let cd_size = u32::from_le_bytes(data[eocd + 12..eocd + 16].try_into().unwrap()) as usize;
        let cd_off = u32::from_le_bytes(data[eocd + 16..eocd + 20].try_into().unwrap()) as usize;

        if cd_off.saturating_add(cd_size) > eocd || total_entries > 16_384 {
            return Err(CodecError::Zip("Invalid Central Directory bounds"));
        }

        let mut entries = Vec::with_capacity(total_entries);
        let mut cur = cd_off;
        for _ in 0..total_entries {
            if cur + 46 > cd_off + cd_size {
                return Err(CodecError::Zip("Truncated Central Directory header"));
            }
            if u32::from_le_bytes(data[cur..cur + 4].try_into().unwrap()) != CDH_SIG {
                return Err(CodecError::Zip("Bad Central Directory header signature"));
            }

            let method = u16::from_le_bytes(data[cur + 10..cur + 12].try_into().unwrap());
            let crc = u32::from_le_bytes(data[cur + 16..cur + 20].try_into().unwrap());
            let comp_sz =
                u32::from_le_bytes(data[cur + 20..cur + 24].try_into().unwrap()) as usize;
            let uncomp_sz =
                u32::from_le_bytes(data[cur + 24..cur + 28].try_into().unwrap()) as usize;
            let name_len = u16::from_le_bytes(data[cur + 28..cur + 30].try_into().unwrap()) as usize;
            let extra_len =
                u16::from_le_bytes(data[cur + 30..cur + 32].try_into().unwrap()) as usize;
            let comment_len =
                u16::from_le_bytes(data[cur + 32..cur + 34].try_into().unwrap()) as usize;
            let lfh_off =
                u32::from_le_bytes(data[cur + 42..cur + 46].try_into().unwrap()) as usize;

            let name_start = cur + 46;
            let name_end = name_start + name_len;
            let next_cur = name_end + extra_len + comment_len;
            if next_cur > cd_off + cd_size {
                return Err(CodecError::Zip("CD entry overflows directory"));
            }

            let name = String::from_utf8_lossy(&data[name_start..name_end]).into_owned();
            entries.push(ZipEntryMeta {
                name,
                method,
                crc32: crc,
                compressed_size: comp_sz,
                uncompressed_size: uncomp_sz,
                local_header_offset: lfh_off,
            });
            cur = next_cur;
        }

        Ok(Self { data, entries })
    }

    pub fn entries(&self) -> &[ZipEntryMeta] {
        &self.entries
    }

    pub fn read_entry(&self, name: &str, max_bytes: usize) -> Result<Vec<u8>, CodecError> {
        let meta = self
            .entries
            .iter()
            .find(|e| e.name == name)
            .ok_or(CodecError::Zip("ZIP entry not found"))?;
        self.read_meta(meta, max_bytes)
    }

    pub fn read_meta(&self, meta: &ZipEntryMeta, max_bytes: usize) -> Result<Vec<u8>, CodecError> {
        if meta.uncompressed_size > max_bytes {
            return Err(CodecError::LimitExceeded("ZIP entry exceeds size ceiling"));
        }
        let off = meta.local_header_offset;
        if off + 30 > self.data.len() {
            return Err(CodecError::Zip("Local File Header out of bounds"));
        }
        if u32::from_le_bytes(self.data[off..off + 4].try_into().unwrap()) != LFH_SIG {
            return Err(CodecError::Zip("Bad Local File Header signature"));
        }
        let lfh_name_len =
            u16::from_le_bytes(self.data[off + 26..off + 28].try_into().unwrap()) as usize;
        let lfh_extra_len =
            u16::from_le_bytes(self.data[off + 28..off + 30].try_into().unwrap()) as usize;

        let payload_start = off + 30 + lfh_name_len + lfh_extra_len;
        let payload_end = payload_start
            .checked_add(meta.compressed_size)
            .ok_or(CodecError::Zip("Payload offset overflow"))?;
        if payload_end > self.data.len() {
            return Err(CodecError::Zip("Compressed payload out of bounds"));
        }

        let compressed = &self.data[payload_start..payload_end];
        let out = match meta.method {
            0 => {
                if compressed.len() > max_bytes {
                    return Err(CodecError::LimitExceeded("Stored ZIP entry exceeds cap"));
                }
                compressed.to_vec()
            }
            8 => decompress_to_vec_with_limit(compressed, max_bytes)
                .map_err(|_| CodecError::Zip("DEFLATE decompression failed or limit hit"))?,
            _ => return Err(CodecError::Zip("Unsupported ZIP compression method")),
        };

        if crc32(&out) != meta.crc32 {
            return Err(CodecError::Zip("ZIP entry CRC-32 mismatch"));
        }
        Ok(out)
    }
}

struct WrittenEntry {
    name: Vec<u8>,
    method: u16,
    crc: u32,
    comp_size: u32,
    uncomp_size: u32,
    lfh_offset: u32,
}

pub struct ZipWriter {
    buf: Vec<u8>,
    entries: Vec<WrittenEntry>,
}

impl Default for ZipWriter {
    fn default() -> Self {
        Self::new()
    }
}

impl ZipWriter {
    pub fn new() -> Self {
        Self {
            buf: Vec::with_capacity(4096),
            entries: Vec::new(),
        }
    }

    pub fn add_stored(&mut self, name: &str, data: &[u8]) {
        self.write_entry(name, data, false);
    }

    pub fn add_deflated(&mut self, name: &str, data: &[u8]) {
        self.write_entry(name, data, true);
    }

    fn write_entry(&mut self, name: &str, data: &[u8], try_deflate: bool) {
        let crc = crc32(data);
        let uncomp_size = data.len() as u32;
        let (method, payload_owned): (u16, Option<Vec<u8>>) = if try_deflate && !data.is_empty() {
            let deflated = compress_to_vec(data, 6);
            if deflated.len() < data.len() {
                (8, Some(deflated))
            } else {
                (0, None)
            }
        } else {
            (0, None)
        };
        let payload = payload_owned.as_deref().unwrap_or(data);
        let comp_size = payload.len() as u32;
        let name_b = name.as_bytes();
        let lfh_offset = self.buf.len() as u32;

        // 30-byte Local File Header (extra_len == 0 for ODT offset-38 compliance)
        self.buf.extend_from_slice(&LFH_SIG.to_le_bytes());
        self.buf.extend_from_slice(&20u16.to_le_bytes()); // version needed: 2.0
        self.buf.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 filename flag
        self.buf.extend_from_slice(&method.to_le_bytes());
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // mod time
        self.buf.extend_from_slice(&0x5421u16.to_le_bytes()); // mod date
        self.buf.extend_from_slice(&crc.to_le_bytes());
        self.buf.extend_from_slice(&comp_size.to_le_bytes());
        self.buf.extend_from_slice(&uncomp_size.to_le_bytes());
        self.buf.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        self.buf.extend_from_slice(&0u16.to_le_bytes()); // extra len = 0
        self.buf.extend_from_slice(name_b);
        self.buf.extend_from_slice(payload);

        self.entries.push(WrittenEntry {
            name: name_b.to_vec(),
            method,
            crc,
            comp_size,
            uncomp_size,
            lfh_offset,
        });
    }

    pub fn finish(mut self) -> Vec<u8> {
        let cd_offset = self.buf.len() as u32;
        for e in &self.entries {
            self.buf.extend_from_slice(&CDH_SIG.to_le_bytes());
            self.buf.extend_from_slice(&20u16.to_le_bytes()); // version made by
            self.buf.extend_from_slice(&20u16.to_le_bytes()); // version needed
            self.buf.extend_from_slice(&0x0800u16.to_le_bytes());
            self.buf.extend_from_slice(&e.method.to_le_bytes());
            self.buf.extend_from_slice(&0u16.to_le_bytes());
            self.buf.extend_from_slice(&0x5421u16.to_le_bytes());
            self.buf.extend_from_slice(&e.crc.to_le_bytes());
            self.buf.extend_from_slice(&e.comp_size.to_le_bytes());
            self.buf.extend_from_slice(&e.uncomp_size.to_le_bytes());
            self.buf.extend_from_slice(&(e.name.len() as u16).to_le_bytes());
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // extra len
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // comment len
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // disk number
            self.buf.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
            self.buf.extend_from_slice(&0u32.to_le_bytes()); // external attrs
            self.buf.extend_from_slice(&e.lfh_offset.to_le_bytes());
            self.buf.extend_from_slice(&e.name);
        }
        let cd_size = (self.buf.len() as u32) - cd_offset;
        let count = self.entries.len() as u16;

        self.buf.extend_from_slice(&EOCD_SIG.to_le_bytes());
        self.buf.extend_from_slice(&0u16.to_le_bytes());
        self.buf.extend_from_slice(&0u16.to_le_bytes());
        self.buf.extend_from_slice(&count.to_le_bytes());
        self.buf.extend_from_slice(&count.to_le_bytes());
        self.buf.extend_from_slice(&cd_size.to_le_bytes());
        self.buf.extend_from_slice(&cd_offset.to_le_bytes());
        self.buf.extend_from_slice(&0u16.to_le_bytes());
        self.buf
    }
}
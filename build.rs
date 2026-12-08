use std::env;
use std::fs;
use std::path::PathBuf;

const SIZES: [usize; 6] = [16, 32, 48, 64, 128, 256];

struct Seg {
    x1: f64,
    y1: f64,
    dx: f64,
    dy: f64,
    inv_l2: f64,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("missing OUT_DIR"));
    let segs = build_segments();

    // Generate 64x64 RGBA buffer for Linux X11 _NET_WM_ICON parity on all targets
    let rgba64 = render_pyramid_rgba(64, &segs);
    fs::write(out_dir.join("scribe_icon.rgba"), &rgba64).expect("failed to write scribe_icon.rgba");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    // 32-byte Win32 .res file header (null resource entry)
    let mut res = Vec::with_capacity(320 * 1024);
    res.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00]);
    res.extend_from_slice(&[0xFF, 0xFF, 0x00, 0x00, 0xFF, 0xFF, 0x00, 0x00]);
    res.extend_from_slice(&[0u8; 16]);

    let mut grp = Vec::with_capacity(6 + SIZES.len() * 14);
    grp.extend_from_slice(&[0x00, 0x00, 0x01, 0x00]);
    grp.extend_from_slice(&(SIZES.len() as u16).to_le_bytes());

    for (idx, &sz) in SIZES.iter().enumerate() {
        let id = (idx + 1) as u16;
        let rgba = if sz == 64 { rgba64.clone() } else { render_pyramid_rgba(sz, &segs) };
        let entry = if sz >= 256 { encode_png_rgba(sz, &rgba) } else { encode_dib_32bpp(sz, &rgba) };
        let dim = if sz >= 256 { 0u8 } else { sz as u8 };

        grp.extend_from_slice(&[dim, dim, 0, 0, 1, 0, 32, 0]);
        grp.extend_from_slice(&(entry.len() as u32).to_le_bytes());
        grp.extend_from_slice(&id.to_le_bytes());

        push_res_header(&mut res, entry.len() as u32, 3, id, 0x1010);
        res.extend_from_slice(&entry);
        align4(&mut res);
    }

    push_res_header(&mut res, grp.len() as u32, 14, 1, 0x1030);
    res.extend_from_slice(&grp);
    align4(&mut res);

    let out_res = out_dir.join("scribe_icon.res");
    fs::write(&out_res, &res).expect("failed to write scribe_icon.res");
    println!("cargo:rustc-link-arg-bin=the_scribe={}", out_res.display());
}

fn build_segments() -> Vec<Seg> {
    let mut raw = vec![
        (0.0, -0.82, -0.86, 0.56),
        (0.0, -0.82, 0.86, 0.56),
        (0.0, -0.82, 0.00, 0.84),
    ];
    let tiers = [
        (-0.82, -0.44, 0.24, -0.30),
        (-0.40, -0.10, 0.48, 0.08),
        (-0.06, 0.24, 0.68, 0.46),
        (0.28, 0.56, 0.86, 0.84),
    ];
    for &(yt, ys, hw, yf) in &tiers {
        raw.push((0.0, yt, -hw, ys));
        raw.push((0.0, yt, hw, ys));
        raw.push((-hw, ys, 0.0, yf));
        raw.push((hw, ys, 0.0, yf));
        let ym_u = 0.5 * (yt + ys);
        let ym_l = 0.5 * (yf + ys);
        raw.push((-hw * 0.5, ym_u, -hw * 0.5, ym_l));
        raw.push((hw * 0.5, ym_u, hw * 0.5, ym_l));
    }
    raw.into_iter()
        .map(|(x1, y1, x2, y2)| {
            let dx = x2 - x1;
            let dy = y2 - y1;
            Seg {
                x1,
                y1,
                dx,
                dy,
                inv_l2: 1.0 / (dx * dx + dy * dy),
                min_x: x1.min(x2),
                max_x: x1.max(x2),
                min_y: y1.min(y2),
                max_y: y1.max(y2),
            }
        })
        .collect()
}

fn line_radius_for_size(size: usize) -> f64 {
    match size {
        16 => 0.052,
        32 => 0.032,
        48 => 0.026,
        _ => 0.024,
    }
}

fn render_pyramid_rgba(size: usize, segs: &[Seg]) -> Vec<u8> {
    let r = line_radius_for_size(size);
    let r2 = r * r;
    let inv_s = 1.0 / size as f64;
    let mut rgba = Vec::with_capacity(size * size * 4);

    for py in 0..size {
        for px in 0..size {
            let (mut sr, mut sg, mut sb, mut hits) = (0.0f64, 0.0f64, 0.0f64, 0u32);
            for sy in 0..4 {
                let ny = ((py as f64 + (sy as f64 + 0.5) * 0.25) * inv_s) * 2.0 - 1.0;
                for sx in 0..4 {
                    let nx = ((px as f64 + (sx as f64 + 0.5) * 0.25) * inv_s) * 2.0 - 1.0;
                    let mut hit = false;
                    for s in segs {
                        if nx < s.min_x - r || nx > s.max_x + r || ny < s.min_y - r || ny > s.max_y + r {
                            continue;
                        }
                        let t = (((nx - s.x1) * s.dx + (ny - s.y1) * s.dy) * s.inv_l2).clamp(0.0, 1.0);
                        let ex = nx - (s.x1 + t * s.dx);
                        let ey = ny - (s.y1 + t * s.dy);
                        if ex * ex + ey * ey <= r2 {
                            hit = true;
                            break;
                        }
                    }
                    if hit {
                        if nx < 0.0 {
                            sr += 245.0;
                            sg += 185.0;
                            sb += 66.0;
                        } else {
                            sr += 194.0;
                            sg += 128.0;
                            sb += 32.0;
                        }
                        hits += 1;
                    }
                }
            }
            if hits == 0 {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                let h = hits as f64;
                rgba.extend_from_slice(&[
                    (sr / h).round() as u8,
                    (sg / h).round() as u8,
                    (sb / h).round() as u8,
                    ((h / 16.0) * 255.0).round() as u8,
                ]);
            }
        }
    }
    rgba
}

fn encode_dib_32bpp(size: usize, rgba: &[u8]) -> Vec<u8> {
    let xor_len = size * size * 4;
    let and_stride = ((size + 31) / 32) * 4;
    let mut out = Vec::with_capacity(40 + xor_len + and_stride * size);
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(size as i32).to_le_bytes());
    out.extend_from_slice(&((size * 2) as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(xor_len as u32).to_le_bytes());
    out.extend_from_slice(&[0u8; 16]);

    for y in (0..size).rev() {
        for x in 0..size {
            let i = (y * size + x) * 4;
            out.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    for y in (0..size).rev() {
        let mut row = vec![0u8; and_stride];
        for x in 0..size {
            if rgba[(y * size + x) * 4 + 3] == 0 {
                row[x >> 3] |= 0x80 >> (x & 7);
            }
        }
        out.extend_from_slice(&row);
    }
    out
}

fn encode_png_rgba(size: usize, rgba: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(size * (1 + size * 4));
    for y in 0..size {
        raw.push(0);
        raw.extend_from_slice(&rgba[y * size * 4..(y + 1) * size * 4]);
    }
    let n_chunks = raw.len().div_ceil(65535);
    let mut zlib = Vec::with_capacity(raw.len() + n_chunks * 5 + 6);
    zlib.extend_from_slice(&[0x78, 0x01]);
    for (idx, chunk) in raw.chunks(65535).enumerate() {
        let len = chunk.len() as u16;
        zlib.push(if idx + 1 == n_chunks { 1 } else { 0 });
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(chunk);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(size as u32).to_be_bytes());
    ihdr.extend_from_slice(&(size as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);

    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    push_png_chunk(&mut png, b"IHDR", &ihdr);
    push_png_chunk(&mut png, b"IDAT", &zlib);
    push_png_chunk(&mut png, b"IEND", &[]);
    png
}

fn push_png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    let mut body = Vec::with_capacity(4 + data.len());
    body.extend_from_slice(tag);
    body.extend_from_slice(data);
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32(&body).to_be_bytes());
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn push_res_header(buf: &mut Vec<u8>, data_size: u32, res_type: u16, res_name: u16, flags: u16) {
    buf.extend_from_slice(&data_size.to_le_bytes());
    buf.extend_from_slice(&32u32.to_le_bytes());
    buf.extend_from_slice(&0xFFFFu16.to_le_bytes());
    buf.extend_from_slice(&res_type.to_le_bytes());
    buf.extend_from_slice(&0xFFFFu16.to_le_bytes());
    buf.extend_from_slice(&res_name.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&flags.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
}

fn align4(buf: &mut Vec<u8>) {
    while buf.len() & 3 != 0 {
        buf.push(0);
    }
}
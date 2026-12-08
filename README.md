# **THE SCRIBE**
<p align="center">
<img width="1280" height="640" alt="TheScribe" src="https://github.com/user-attachments/assets/59c61c08-3885-44e2-bb8f-c44a0a474041" />
</p>

<p align="center">
  <img src="https://img.shields.io/badge/SPEC-DONEWARE-030508?style=flat-square&labelColor=0a101a&color=b91d2a" alt="Specification: Doneware">
  <img src="https://img.shields.io/badge/ARCH-BARE_METAL-030508?style=flat-square&labelColor=0a101a&color=e5d160" alt="Architecture: Bare Metal">
  <img src="https://img.shields.io/badge/CORE-RUST-030508?style=flat-square&labelColor=0a101a&color=fefefe" alt="Core: Rust ">
  <img src="https://img.shields.io/badge/STATUS-RELEASE-030508?style=flat-square&labelColor=0a101a&color=7bd659" alt="Status">
</p>

<p align="center"><b>Author:</b> E. Martin (<a href="https://enmeicorp.pages.dev/">ENMEI [ CORP ]</a> | <a href="https://orcid.org/0009-0001-6712-314X">ORCID</a>) &middot; <b>License:</b> <a href="LICENSE">MIT</a> &amp; <a href="THIRD_PARTY_LICENSES.md">Embedded Fonts</a></p>

---

## // MANIFESTO: Writing Without Surrender

Modern editors rent your words back to you behind telemetry, Electron runtimes, and breaking updates. **The Scribe** is a self-contained **Digital Artifact**: a single static binary with **zero GPU, zero DLLs, zero external runtime files, and zero network calls**.

It unifies calibrated A4 desktop typography, bidirectional archival codecs, and an **8 GiB self-sealing cryptographic vault embedded inside its own executable**.

---

### ⚙️ ARCHITECTURAL SOVEREIGNTY (Pure Rust 2024)

* **Zero-Dependency Silicon Rasterizer:** 32-bit & 64-bit Dual-Pixel SWAR alpha compositing, L1-resident `const` Velvet-Gamma LUTs with dark-ink stem darkening, pre-scaled plate mip caching, and `0.0%` idle CPU event-driven pacing.
* **5-Target Air-Gapped Pentarchy:** Static `+crt-static` builds for Windows (`x64`, `ARM64`) and Linux `musl` (`x64`, `ARM64`, `RISC-V 64`) over direct Win32 GDI / pure-Rust X11 wire protocol (`x11rb`).
* **Procedural 4-Tier Isometric Icon (`build.rs`):** Zero build-dependencies; compile-time 4x4 SSAA ochre pyramid exported to multi-resolution Win32 `.res` (16-256 px) and 64x64 X11 `_NET_WM_ICON`.
* **26-Font Embedded Foundry:** *Spectral*, *Vollkorn*, *EB Garamond*, *Cardo*, *Courier Prime*, *JetBrains Mono*, *Inter*, and *NewCM Math* compiled directly into the binary, with synthetic bold/oblique fallbacks.

### 📐 METROLOGY, CODECS & HYBRID PDF/A-3b

* **Calibrated A4 Scriptorium:** Millimetric rulers, drag-and-snap cyan guides, movable 3mm–65mm margin verniers, up to 16 tabs, coalescing Undo/Redo, 48 kHz procedural brown-noise focus audio (Windows), and live `EN / FR / ES / RU` UI.
* **Illumination Plates:** PNG/JPEG ingestion (≤ 5 MiB, ≤ 4096px) with alpha click-through, 8-handle 3mm-bleed transform rig, and corridor text wrapping.
* **7 Bidirectional Document Formats:** Native lossless `.tscr`, `.docx`, `.odt`, `.tex` (dual-engine `iftex` export, preamble/geometry, academic tables/bibliography, diacritics, and sidecar PNG figures), `.md`, `.txt`, and **Hybrid ISO 19005-3 PDF/A-3b** (vector A4 + embedded `/Type0` fonts + `/AF codex.tscr` Guard-Tail for 100% lossless re-opening in `< 1 ms`, rejecting foreign PDFs with zero parser bloat).

### 🛡️ CITADEL: IN-EXECUTABLE 8 GiB VAULT

* **Self-Sealing Monolith:** Stores up to **8 GiB** (`131,072 × 64 KiB` sectors) directly inside the executable overlay with extension-safe atomic shadow-swap.
* **Cryptographic & Deep-Space Armor:** **Argon2id** KDF (locked once per session in `VirtualLock`/`mlock` masked RAM), **ChaCha20-Poly1305** AEAD bound to `(doc_id, chunk_index, generation)`, **Slice-by-8 CRC-32**, **3× TMR** majority-voted sector headers, and **256-way cache-tiled Reed-Solomon RS(255,223)** healing any 4 KiB contiguous burst wipe.

<p align="center">
<img width="1600" height="900" alt="scribe-architecture" src="https://github.com/user-attachments/assets/c30f98c8-eca2-4c36-b759-c94e27686e02" />
</p>

---

### BUILDING FROM SOURCE & TESTS

```powershell
$env:RUSTFLAGS = "-C target-feature=+crt-static -D warnings"
cargo check --all-targets
cargo test
cargo test --test codec_suite tectonic_compile_exported_tex -- --ignored
cargo run --release --bin test_vault
cargo build --release --bin the_scribe
```

---
### 💾 VERIFICATION (`SHA256SUMS.txt`)

Verify any downloaded monolith against the attached `SHA256SUMS.txt`:
* **Windows (PowerShell):** `Get-FileHash .\The-Scribe-win-x64.exe -Algorithm SHA256`
* **Linux:** `sha256sum -c SHA256SUMS.txt`

*(Note: Place the binary in a writable folder if you intend to seal documents into the executable vault. Losing your Master Pass Key permanently locks encrypted vault sectors—there is no recovery backdoor.)*

---

### 📜 ACKNOWLEDGMENTS & CREDITS

This artifact stands on deterministic open-source Rust engineering, open typography, and aerospace standards:

* **Cryptography & Error Correction:** [RustCrypto `argon2`](https://github.com/RustCrypto/password-hashes) & [`chacha20poly1305`](https://github.com/RustCrypto/AEADs), [`reedsolomon`](https://crates.io/crates/reedsolomon) implementing the [CCSDS Channel Coding Blue Book RS(255,223)](https://public.ccsds.org) (Voyager / Rosetta lineage), and [`miniz_oxide`](https://github.com/Frommi/miniz_oxide).
* **Typography & Imaging:** [`fontdue`](https://github.com/mooman219/fontdue), [`image`](https://github.com/image-rs/image), and the 26-face open foundry (*Spectral*, *Vollkorn*, *EB Garamond*, *Cardo*, *Courier Prime*, *JetBrains Mono*, *Inter*, *New Computer Modern Math*).
* **Storage, Audio & Native Wire Protocols:** [`rusqlite`](https://github.com/rusqlite/rusqlite) (bundled static SQLite), [`rodio`](https://github.com/RustAudio/rodio), [`windows-sys`](https://github.com/microsoft/windows-rs), and [`x11rb`](https://github.com/psychon/x11rb).
* **Standards & Optical Ergonomics:** ISO 19005-3 (PDF/A-3b), ECMA-376 (`.docx`), OASIS OpenDocument (`.odt`), and perceptual dark-ink stem-darkening grounded in Robert Bringhurst / University of Reading legibility principles.

*Resisting entropy. — ENMEI [CORP] 延命株式会社 , 2026.*
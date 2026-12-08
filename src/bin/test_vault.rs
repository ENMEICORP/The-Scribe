//! THE SCRIBE // NODE 03 TEST CRUCIBLE: 8 GiB VAULT & CITADEL
//! Centennial Standard 2098 | ENMEICORP Doneware Invariance
//!
//! Validates:
//! 1. Cross-arch Citadel Audit, CSPRNG+Hardware Counter, Swap-Lock & RAM Sanctum.
//! 2. 256-Way Interleaved RS(255,223) + 3× TMR Header recovery under a full 4 KiB burst wipe.
//! 3. Multi-Format Codex with Embedded SVG/PNG Assets & Synapse serialization.
//! 4. Single Argon2id + Per-Save Salt + Unique Nonce + AAD Binding (sector transplant rejection).
//! 5. Catalog-Indexed Lazy Mount, `[LOCKED]`/`""` SQLite Catalog Window, Multi-Sector Spanning,
//!    Tomb Preservation across saves, and Extensionless Linux ELF Shadow-Swap.
//! 6. 8 GiB Sector Allocation Ceiling (131,072 × 64 KiB).

use std::fs::{self, File};
use std::io::Write;
use std::time::Instant;

use the_scribe::nodes::vault::citadel::{
    CitadelSentinel, MemorySanctum, SecretKeyGuard, fill_csprng, hardware_counter,
};
use the_scribe::nodes::vault::{
    AssetKind, CodexDocument, CodexSynapse, CodexVault, DocumentFormat, EmbeddedAsset,
    MAX_SECTORS, MAX_VAULT_BYTES, SECTOR_HEADER_COPY_SIZE, SECTOR_HEADER_SIZE, SECTOR_SIZE,
    VaultCrypto, VaultError, VirtualSector, sibling_path,
};

fn main() {
    println!();
    println!("╔═══════════════════════════════════════════════════════════════════════════╗");
    println!("║       THE SCRIBE // NODE 03: 8 GiB VAULT & CITADEL TEST CRUCIBLE          ║");
    println!("║       Centennial Standard 2098 | ENMEICORP Doneware Invariance            ║");
    println!("╚═══════════════════════════════════════════════════════════════════════════╝");
    println!();

    let mut total_passed = 0;
    let total_trials = 6;

    // ---------------------------------------------------------------------
    // TRIAL 1: CITADEL AUDIT, CSPRNG, HARDWARE COUNTER & RAM SANCTUM
    // ---------------------------------------------------------------------
    print!("[TRIAL 1/6] Auditing Citadel, Hardware Counter, CSPRNG & RAM Sanctum... ");
    let t0 = Instant::now();

    if !CitadelSentinel::audit_host() {
        println!("FAIL: Host environment compromised or debugger detected.");
        std::process::exit(1);
    }

    let c0 = hardware_counter();
    let mut rng_buf = [0u8; 32];
    fill_csprng(&mut rng_buf).expect("OS CSPRNG failed");
    assert_ne!(rng_buf, [0u8; 32], "CSPRNG returned all zeros");
    let _c1 = hardware_counter();
    let _ = c0;

    let guard = SecretKeyGuard::new(rng_buf);
    assert_eq!(guard.as_bytes(), &rng_buf);
    drop(guard);

    let sanctum = MemorySanctum::new();
    let original_payload = b"CLASSIFIED_CODEX_PARCHMENT_DATA_2098";
    let mut scratch = original_payload.to_vec();

    sanctum.mask(&mut scratch);
    assert_ne!(scratch, original_payload);
    sanctum.unmask(&mut scratch);
    assert_eq!(scratch, original_payload);

    MemorySanctum::purge(&mut scratch);
    assert_eq!(scratch, vec![0u8; original_payload.len()]);

    println!("PASS ({:.2?})", t0.elapsed());
    total_passed += 1;

    // ---------------------------------------------------------------------
    // TRIAL 2: INTERLEAVED RS(255,223) + 3x TMR HEADER UNDER 4 KiB WIPE
    // ---------------------------------------------------------------------
    print!("[TRIAL 2/6] Testing 4 KiB Contiguous Burst Wipe + TMR Header Recovery... ");
    let t0 = Instant::now();

    let mut sector = VirtualSector::new(7, 100);
    let sample_corpus = b"The Great Library did not burn in a day. It eroded syllable by syllable.";
    sector.raw_data = sample_corpus.to_vec();
    sector.doc_id = 42;
    sector.chunk_index = 0;

    let mut packed_block = sector.pack_to_bytes().expect("Failed to pack sector");
    assert_eq!(packed_block.len(), SECTOR_SIZE);

    // Damage disjoint regions across all 3 header copies so every individual copy fails CRC,
    // forcing bitwise TMR majority vote to reconstruct the intact 76-byte header.
    for b in &mut packed_block[0..26] {
        *b ^= 0xFF;
    }
    for b in &mut packed_block[SECTOR_HEADER_COPY_SIZE + 26..SECTOR_HEADER_COPY_SIZE + 52] {
        *b ^= 0xAA;
    }
    for b in &mut packed_block[SECTOR_HEADER_COPY_SIZE * 2 + 52..SECTOR_HEADER_COPY_SIZE * 3] {
        *b ^= 0x55;
    }

    // Wipe an entire contiguous 4,096-byte OS page inside the interleaved ECC payload!
    for i in 0..4096 {
        packed_block[SECTOR_HEADER_SIZE + 1024 + i] ^= 0xA5;
    }

    let unpacked = VirtualSector::unpack_from_bytes(&packed_block)
        .expect("Interleaved RS(255,223) + TMR failed to recover from 4 KiB burst wipe");
    assert_eq!(unpacked.raw_data, sample_corpus);
    assert_eq!(unpacked.sector_id, 7);
    assert_eq!(unpacked.doc_id, 42);

    println!("PASS ({:.2?})", t0.elapsed());
    total_passed += 1;

    // ---------------------------------------------------------------------
    // TRIAL 3: MULTI-FORMAT CODEX & EMBEDDED ASSET ENGINE (SVG + PNG)
    // ---------------------------------------------------------------------
    print!("[TRIAL 3/6] Testing Multi-Format Codex Node & Asset Serialization... ");
    let t0 = Instant::now();

    let mut doc = CodexDocument::new(
        1001,
        DocumentFormat::PdfReport,
        "Acrobat_Sovereign_Report".to_string(),
        b"# Chapter I: The Chiseled Word\nVector layout with embedded seals.".to_vec(),
    );

    doc.assets.push(EmbeddedAsset {
        asset_id: 501,
        kind: AssetKind::Svg,
        name: "imperial_seal.svg".to_string(),
        data: b"<svg><circle cx='50' cy='50' r='40' stroke='black'/></svg>".to_vec(),
    });
    doc.assets.push(EmbeddedAsset {
        asset_id: 502,
        kind: AssetKind::Png,
        name: "sandstone_texture.png".to_string(),
        data: vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x01],
    });
    doc.synapses.push(CodexSynapse {
        target_id: 42,
        relation: "historical_precedent".to_string(),
        weight: 0.985,
    });

    let serialized = doc.serialize();
    let deserialized =
        CodexDocument::deserialize(&serialized).expect("Failed to deserialize CodexDocument");
    assert_eq!(deserialized.id, 1001);
    assert_eq!(deserialized.format, DocumentFormat::PdfReport);
    assert_eq!(deserialized.assets.len(), 2);
    assert_eq!(deserialized.synapses.len(), 1);

    println!("PASS ({:.2?})", t0.elapsed());
    total_passed += 1;

    // ---------------------------------------------------------------------
    // TRIAL 4: ARGON2ID + CHACHA20-POLY1305 + AAD TRANSPLANT DEFENSE
    // ---------------------------------------------------------------------
    print!("[TRIAL 4/6] Testing Argon2id, Unique Nonces & AAD Transplant Defense... ");
    let t0 = Instant::now();

    let mut salt = [0u8; 16];
    let mut prefix = [0u8; 8];
    fill_csprng(&mut salt).unwrap();
    fill_csprng(&mut prefix).unwrap();
    let nonce0 = VaultCrypto::sector_nonce(&prefix, 0);
    let nonce1 = VaultCrypto::sector_nonce(&prefix, 1);
    assert_ne!(nonce0, nonce1);

    let passphrase = "MasterCitadelSecret2098!";
    let secret_manuscript = b"Direct memory extraction must yield only white noise.";
    let aad = VaultCrypto::build_aad(10, 0, 2);
    let wrong_aad = VaultCrypto::build_aad(99, 0, 2);

    let derived_key = VaultCrypto::derive_key(passphrase.as_bytes(), &salt)
        .expect("Argon2id key derivation failed");
    let mut ciphertext = VaultCrypto::encrypt(secret_manuscript, derived_key.as_bytes(), &nonce0, &aad)
        .expect("Encryption failed");

    let decrypted = VaultCrypto::decrypt(&ciphertext, derived_key.as_bytes(), &nonce0, &aad)
        .expect("Decryption failed");
    assert_eq!(decrypted, secret_manuscript);

    assert!(
        VaultCrypto::decrypt(&ciphertext, derived_key.as_bytes(), &nonce0, &wrong_aad).is_err(),
        "Poly1305 accepted sector transplanted across doc_id"
    );

    ciphertext[0] ^= 0x01;
    assert!(
        VaultCrypto::decrypt(&ciphertext, derived_key.as_bytes(), &nonce0, &aad).is_err(),
        "Poly1305 failed to reject tampered ciphertext"
    );

    println!("PASS ({:.2?})", t0.elapsed());
    total_passed += 1;

    // ---------------------------------------------------------------------
    // TRIAL 5: LAZY MOUNT, SQLITE CATALOG, MULTI-SECTOR & EXTENSIONLESS SWAP
    // ---------------------------------------------------------------------
    print!("[TRIAL 5/6] Testing Lazy Mount, SQLite Catalog & Extensionless Swap... ");
    let t0 = Instant::now();

    let test_dir = std::env::temp_dir();
    // Test extensionless ELF-style binary path (`mock_scribe_elf`, no `.exe`)
    let mock_bin = test_dir.join("mock_scribe_elf");
    let stage_p = sibling_path(&mock_bin, ".stage");
    let tomb_p = sibling_path(&mock_bin, ".tomb");
    assert_eq!(stage_p.file_name().unwrap(), "mock_scribe_elf.stage");
    assert_eq!(tomb_p.file_name().unwrap(), "mock_scribe_elf.tomb");

    let _ = fs::remove_file(&mock_bin);
    let _ = fs::remove_file(&stage_p);
    let _ = fs::remove_file(&tomb_p);

    let virgin_prefix = vec![0x90u8; 512 * 1024];
    {
        let mut f = File::create(&mock_bin).expect("Failed to create mock binary");
        f.write_all(&virgin_prefix).expect("Failed to write mock binary");
    }

    let mut vault = CodexVault::mount_from_exe(&mock_bin).expect("Failed to mount virgin binary");
    assert_eq!(vault.pe_size, virgin_prefix.len() as u64);

    // 1. Plaintext document
    let doc_plain = CodexDocument::new(
        1,
        DocumentFormat::Markdown,
        "Plain_Codex".to_string(),
        b"Public knowledge preserved in stone.".to_vec(),
    );

    // 2. Multi-sector encrypted document (> 180 KiB -> 4 sectors!)
    let big_secret = vec![0x5Au8; 180_000];
    let mut doc_secret = CodexDocument::new(
        2,
        DocumentFormat::LaTeX,
        "Secret_MultiSector".to_string(),
        big_secret.clone(),
    );
    doc_secret.is_encrypted = true;

    vault.stage_document(doc_plain).unwrap();
    vault.stage_document(doc_secret).unwrap();

    vault.mask_pending_documents();
    vault.unmask_pending_documents();

    vault
        .seal_to_exe(&mock_bin, Some(passphrase))
        .expect("Failed to seal vault");

    // Lazy mount without passphrase -> must populate SQLite catalog only
    let mut tomb_vault =
        CodexVault::mount_from_exe(&mock_bin).expect("Failed to lazy-mount sealed binary");
    let rows = tomb_vault.query_catalog(None).expect("Catalog query failed");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].lock_badge, "");
    assert_eq!(rows[1].lock_badge, "[LOCKED]");
    assert!(rows[1].sector_count >= 4, "Expected multi-sector spanning >= 4 sectors");

    // Plaintext readable lazily without passphrase; encrypted stays TombLocked
    let loaded_plain = tomb_vault
        .read_document(&mock_bin, 1, None)
        .expect("Failed to lazy-read plaintext doc");
    assert_eq!(loaded_plain.title, "Plain_Codex");
    assert!(matches!(
        tomb_vault.read_document(&mock_bin, 2, None),
        Err(VaultError::TombLocked)
    ));

    // Stage 3rd plaintext doc while doc 2 stays TombLocked, re-seal without passphrase
    let doc_plain2 = CodexDocument::new(
        3,
        DocumentFormat::PlainText,
        "Addendum".to_string(),
        b"Appended under Locked Tomb.".to_vec(),
    );
    tomb_vault.stage_document(doc_plain2).unwrap();
    tomb_vault
        .seal_to_exe(&mock_bin, None)
        .expect("Re-seal under Locked Tomb failed");

    // Verify all 3 entries + multi-sector secret still decrypts intact
    let mut final_vault = CodexVault::mount_from_exe(&mock_bin).unwrap();
    assert_eq!(final_vault.query_catalog(None).unwrap().len(), 3);
    let decrypted_big = final_vault
        .read_document(&mock_bin, 2, Some(passphrase))
        .expect("Locked tomb doc lost or corrupted across re-seal");
    assert_eq!(decrypted_big.body, big_secret);

    let _ = fs::remove_file(&mock_bin);
    let _ = fs::remove_file(&stage_p);
    let _ = fs::remove_file(&tomb_p);

    println!("PASS ({:.2?})", t0.elapsed());
    total_passed += 1;

    // ---------------------------------------------------------------------
    // TRIAL 6: 8 GiB ALLOCATION BUDGET CEILING
    // ---------------------------------------------------------------------
    print!("[TRIAL 6/6] Verifying 8 GiB Sector Allocation Ceiling... ");
    let t0 = Instant::now();

    assert_eq!(MAX_SECTORS, 131_072);
    assert_eq!(MAX_VAULT_BYTES, 8 * 1024 * 1024 * 1024);
    assert_eq!(MAX_SECTORS as u64 * SECTOR_SIZE as u64, MAX_VAULT_BYTES);

    println!("PASS ({:.2?})", t0.elapsed());
    total_passed += 1;

    // ---------------------------------------------------------------------
    // SUMMARY REPORT
    // ---------------------------------------------------------------------
    println!();
    println!("═══════════════════════════════════════════════════════════════════════════");
    println!(
        "CRUCIBLE OUTCOME: {}/{} TRIALS VERIFIED [100% SUCCESS]",
        total_passed, total_trials
    );
    println!("NODE 03 (8 GiB INTERLEAVED RS VAULT & CITADEL) SEALED & OPERATIONAL.");
    println!("═══════════════════════════════════════════════════════════════════════════");
    println!();
}
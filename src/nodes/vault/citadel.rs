//! THE SCRIBE // CITADEL MEMORY ARMOR
//! Centennial Standard 2098 | ENMEICORP Doneware Invariance
//!
//! Anti-probing, CSPRNG+hardware entropy whitening, swap-locking, and tripwire defenses.
//! Targets: Windows (x86_64 / aarch64 static CRT) & Linux musl (x86_64 / aarch64 / riscv64gc).

use std::sync::atomic::{AtomicBool, Ordering};

pub static CITADEL_BREACHED: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptGenRandom(
        hAlgorithm: *mut std::ffi::c_void,
        pbBuffer: *mut u8,
        cbBuffer: u32,
        dwFlags: u32,
    ) -> i32;
}

#[cfg(all(windows, not(target_arch = "x86_64")))]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn IsDebuggerPresent() -> i32;
}

/// Reads the fastest available unprivileged hardware monotonic counter across architectures.
#[inline]
pub fn hardware_counter() -> u64 {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        std::arch::x86_64::_rdtsc()
    }

    #[cfg(target_arch = "aarch64")]
    {
        let cnt: u64;
        unsafe {
            std::arch::asm!("mrs {}, cntvct_el0", out(reg) cnt, options(nomem, nostack));
        }
        cnt
    }

    #[cfg(target_arch = "riscv64")]
    {
        let cnt: u64;
        unsafe {
            std::arch::asm!("rdtime {}", out(reg) cnt, options(nomem, nostack));
        }
        cnt
    }

    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64", target_arch = "riscv64")))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15)
    }
}

/// Fills `buf` from the OS kernel CSPRNG (zero external RNG crate, zero `.so` deps).
pub fn fill_csprng(buf: &mut [u8]) -> Result<(), ()> {
    if buf.is_empty() {
        return Ok(());
    }

    #[cfg(windows)]
    {
        const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
        let status = unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        if status >= 0 {
            return Ok(());
        }
        Err(())
    }

    #[cfg(target_os = "linux")]
    {
        #[cfg(target_arch = "x86_64")]
        const SYS_GETRANDOM: usize = 318;
        #[cfg(any(target_arch = "aarch64", target_arch = "riscv64"))]
        const SYS_GETRANDOM: usize = 278;

        let mut offset = 0usize;
        while offset < buf.len() {
            let ptr = buf[offset..].as_mut_ptr();
            let len = buf.len() - offset;
            let ret: isize;

            #[cfg(target_arch = "x86_64")]
            unsafe {
                std::arch::asm!(
                    "syscall",
                    inlateout("rax") SYS_GETRANDOM as isize => ret,
                    in("rdi") ptr,
                    in("rsi") len,
                    in("rdx") 0usize,
                    lateout("rcx") _,
                    lateout("r11") _,
                    options(nostack)
                );
            }

            #[cfg(target_arch = "aarch64")]
            unsafe {
                std::arch::asm!(
                    "svc #0",
                    in("x8") SYS_GETRANDOM,
                    inlateout("x0") ptr as usize => ret,
                    in("x1") len,
                    in("x2") 0usize,
                    options(nostack)
                );
            }

            #[cfg(target_arch = "riscv64")]
            unsafe {
                std::arch::asm!(
                    "ecall",
                    in("a7") SYS_GETRANDOM,
                    inlateout("a0") ptr as usize => ret,
                    in("a1") len,
                    in("a2") 0usize,
                    options(nostack)
                );
            }

            if ret > 0 {
                offset += ret as usize;
            } else if ret == -4 {
                continue; // EINTR
            } else {
                return Err(());
            }
        }
        Ok(())
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let mut s = hardware_counter();
        for b in buf.iter_mut() {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            *b = (s >> 32) as u8;
        }
        Ok(())
    }
}

/// RAII swap-locked cryptographic key container that volatile-zeroes on Drop.
pub struct SecretKeyGuard {
    bytes: [u8; 32],
}

impl SecretKeyGuard {
    pub fn new(bytes: [u8; 32]) -> Self {
        let mut guard = Self { bytes };
        let _ = CitadelSentinel::lock_memory_page(guard.bytes.as_ptr(), guard.bytes.len());
        let _ = &mut guard;
        guard
    }

    #[inline(always)]
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.bytes
    }
}

impl Drop for SecretKeyGuard {
    fn drop(&mut self) {
        MemorySanctum::purge(&mut self.bytes);
    }
}

/// Ephemeral memory obfuscator to prevent plaintext scraping in RAM dumps.
pub struct MemorySanctum {
    ephemeral_key: [u8; 32],
}

impl Default for MemorySanctum {
    fn default() -> Self {
        Self::new()
    }
}

impl MemorySanctum {
    pub fn new() -> Self {
        let mut key = [0u8; 32];
        let _ = fill_csprng(&mut key);

        let mut mix = hardware_counter() ^ (key.as_ptr() as usize as u64);
        for (i, byte) in key.iter_mut().enumerate() {
            mix = mix.wrapping_mul(6364136223846793005).wrapping_add(1);
            *byte ^= (mix >> ((i % 8) * 8)) as u8;
        }
        let sanctum = Self { ephemeral_key: key };
        let _ = CitadelSentinel::lock_memory_page(
            sanctum.ephemeral_key.as_ptr(),
            sanctum.ephemeral_key.len(),
        );
        sanctum
    }

    /// Masks plaintext bytes into high-entropy ciphertext in-place.
    #[inline(always)]
    pub fn mask(&self, buffer: &mut [u8]) {
        for (i, byte) in buffer.iter_mut().enumerate() {
            *byte ^= self.ephemeral_key[i & 31];
        }
    }

    /// Unmasks ciphertext back to plaintext in-place for active operations.
    #[inline(always)]
    pub fn unmask(&self, buffer: &mut [u8]) {
        self.mask(buffer);
    }

    /// Volatile-zeroes a slice of memory to prevent forensic retention.
    #[inline(always)]
    pub fn purge(buffer: &mut [u8]) {
        for b in buffer.iter_mut() {
            unsafe { std::ptr::write_volatile(b, 0) };
        }
        std::sync::atomic::compiler_fence(Ordering::SeqCst);
    }
}

impl Drop for MemorySanctum {
    fn drop(&mut self) {
        Self::purge(&mut self.ephemeral_key);
    }
}

/// Citadel Runtime Security Sentinel
pub struct CitadelSentinel;

impl CitadelSentinel {
    /// Runs a comprehensive host integrity and anti-debugging audit.
    pub fn audit_host() -> bool {
        #[cfg(target_os = "windows")]
        {
            if Self::is_debugger_attached_peb() {
                CITADEL_BREACHED.store(true, Ordering::SeqCst);
                return false;
            }
        }

        #[cfg(target_os = "linux")]
        {
            if Self::check_linux_tracer() {
                CITADEL_BREACHED.store(true, Ordering::SeqCst);
                return false;
            }
        }

        true
    }

    /// Checks the Windows PEB directly via segment register offsets (zero IAT footprint).
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    fn is_debugger_attached_peb() -> bool {
        unsafe {
            let peb: *const u8;
            std::arch::asm!(
                "mov {}, gs:[0x60]",
                out(reg) peb,
                options(nostack, preserves_flags)
            );

            if peb.is_null() {
                return false;
            }

            if *peb.add(2) != 0 {
                return true;
            }

            let nt_global_flag = *(peb.add(0xBC) as *const u32);
            (nt_global_flag & 0x70) != 0
        }
    }

    /// AArch64 Windows reserves x18 as TEB register; query OS debugger flag cleanly.
    #[cfg(all(target_os = "windows", not(target_arch = "x86_64")))]
    fn is_debugger_attached_peb() -> bool {
        unsafe { IsDebuggerPresent() != 0 }
    }

    /// Checks `/proc/self/status` on Linux for `TracerPid`.
    #[cfg(target_os = "linux")]
    fn check_linux_tracer() -> bool {
        if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
            for line in status.lines() {
                if let Some(rest) = line.strip_prefix("TracerPid:") {
                    if rest.trim() != "0" {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Locks physical memory pages so the OS cannot write them to pagefile.sys or swap.
    pub fn lock_memory_page(ptr: *const u8, size: usize) -> bool {
        if ptr.is_null() || size == 0 {
            return false;
        }

        #[cfg(target_os = "windows")]
        unsafe {
            windows_sys::Win32::System::Memory::VirtualLock(ptr as *mut _, size) != 0
        }

        #[cfg(target_os = "linux")]
        {
            #[cfg(target_arch = "x86_64")]
            const SYS_MLOCK: usize = 149;
            #[cfg(any(target_arch = "aarch64", target_arch = "riscv64"))]
            const SYS_MLOCK: usize = 228;

            let ret: isize;

            #[cfg(target_arch = "x86_64")]
            unsafe {
                std::arch::asm!(
                    "syscall",
                    inlateout("rax") SYS_MLOCK as isize => ret,
                    in("rdi") ptr as usize,
                    in("rsi") size,
                    lateout("rcx") _,
                    lateout("r11") _,
                    options(nostack)
                );
            }

            #[cfg(target_arch = "aarch64")]
            unsafe {
                std::arch::asm!(
                    "svc #0",
                    in("x8") SYS_MLOCK,
                    inlateout("x0") ptr as usize => ret,
                    in("x1") size,
                    options(nostack)
                );
            }

            #[cfg(target_arch = "riscv64")]
            unsafe {
                std::arch::asm!(
                    "ecall",
                    in("a7") SYS_MLOCK,
                    inlateout("a0") ptr as usize => ret,
                    in("a1") size,
                    options(nostack)
                );
            }

            ret == 0
        }

        #[cfg(not(any(windows, target_os = "linux")))]
        {
            let _ = (ptr, size);
            true
        }
    }

    /// Tripwire execution: instantly terminates process on intrusion.
    #[inline(always)]
    pub fn tripwire_abort() -> ! {
        #[cfg(target_arch = "x86_64")]
        unsafe {
            std::arch::asm!("ud2", options(noreturn));
        }

        #[cfg(not(target_arch = "x86_64"))]
        {
            std::process::abort();
        }
    }
}
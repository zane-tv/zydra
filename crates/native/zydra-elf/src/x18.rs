//! macOS 26.4+ `x18` ABI toggle detector and static AArch64 `.text` scanner.
//!
//! Android ARM64 binaries (especially those compiled with Clang ShadowCallStack) use `x18` as
//! a platform register, whereas Darwin historically reserved `x18` for the kernel/platform ABI.
//! macOS 26.4+ introduced an `x18` ABI toggle gated by OS version and process entitlement.

use std::process::Command;

/// Minimum macOS version `(major, minor)` supporting the `x18` ABI toggle.
pub const MIN_MACOS_X18_VERSION: (u32, u32) = (26, 4);

/// Known entitlement keys enabling the macOS `x18` platform register ABI toggle.
pub const X18_ENTITLEMENT_KEYS: &[&str] = &[
    "com.apple.developer.x18-abi",
    "com.apple.developer.kernel.x18-register",
    "com.apple.security.x18-abi",
    "com.apple.private.x18-abi",
];

/// Result of probing the host OS and current process for macOS 26.4+ `x18` ABI toggle support.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct X18AbiSupport {
    pub host_arch: String,
    pub is_aarch64_host: bool,
    pub os_version: Option<String>,
    pub os_major: u32,
    pub os_minor: u32,
    pub os_patch: u32,
    pub os_supports_toggle: bool,
    pub entitlement_present: bool,
    pub matched_entitlements: Vec<String>,
}

impl X18AbiSupport {
    /// True when the host is ARM64 macOS 26.4+ AND the current process carries an `x18` ABI entitlement.
    pub fn is_supported(&self) -> bool {
        self.is_aarch64_host && self.os_supports_toggle && self.entitlement_present
    }

    /// True when the host OS itself is ARM64 macOS 26.4+ capable of toggling `x18`, regardless of entitlement.
    pub fn is_os_capable(&self) -> bool {
        self.is_aarch64_host && self.os_supports_toggle
    }
}

/// Parse a dotted macOS version string such as `"26.4"`, `"26.5"`, or `"15.3.1"`.
pub fn parse_macos_version(raw: &str) -> Option<(u32, u32, u32)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut parts = trimmed.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    let patch = parts
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    Some((major, minor, patch))
}

/// Return true if macOS `(major, minor)` is `>= 26.4`.
#[inline]
pub const fn is_macos_x18_capable(major: u32, minor: u32) -> bool {
    major > MIN_MACOS_X18_VERSION.0
        || (major == MIN_MACOS_X18_VERSION.0 && minor >= MIN_MACOS_X18_VERSION.1)
}

/// Inspect a code-signing XML entitlements plist for an enabled `x18` ABI entitlement key.
pub fn parse_x18_entitlement_plist(plist_xml: &str) -> Vec<String> {
    let mut matched = Vec::new();
    for &key in X18_ENTITLEMENT_KEYS {
        let needle = format!("<key>{key}</key>");
        if let Some(pos) = plist_xml.find(&needle) {
            let after = plist_xml[pos + needle.len()..].trim_start();
            if after.starts_with("<true/>") || after.starts_with("<true />") {
                matched.push(key.to_string());
            }
        }
    }
    matched
}

/// Query macOS product version via `sysctlbyname("kern.osproductversion")` with `sw_vers` fallback.
#[cfg(target_os = "macos")]
fn query_macos_product_version() -> Option<String> {
    if let Some(v) = sysctl_os_product_version() {
        return Some(v);
    }
    let output = Command::new("sw_vers").arg("-productVersion").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

#[cfg(not(target_os = "macos"))]
fn query_macos_product_version() -> Option<String> {
    let _ = Command::new;
    None
}

#[cfg(target_os = "macos")]
fn sysctl_os_product_version() -> Option<String> {
    let name = b"kern.osproductversion\0";
    let mut len: libc::size_t = 0;

    // SAFETY: Standard macOS `sysctlbyname` size query with valid NUL-terminated C string.
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr().cast::<libc::c_char>(),
            std::ptr::null_mut(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 || len == 0 || len > 128 {
        return None;
    }

    let mut buf = vec![0u8; len];
    // SAFETY: `buf` is allocated with `len` bytes returned by the first `sysctlbyname` call.
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr().cast::<libc::c_char>(),
            buf.as_mut_ptr().cast::<libc::c_void>(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return None;
    }
    if let Some(nul) = buf.iter().position(|&b| b == 0) {
        buf.truncate(nul);
    }
    let s = String::from_utf8(buf).ok()?;
    let trimmed = s.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Read the current process's embedded code-signing entitlements plist via `csops(CS_OPS_ENTITLEMENTS_BLOB)`.
#[cfg(target_os = "macos")]
fn query_process_entitlements_plist() -> Option<String> {
    const CS_OPS_ENTITLEMENTS_BLOB: libc::c_uint = 7;
    const CSMAGIC_EMBEDDED_ENTITLEMENTS: u32 = 0xfade_7171;
    const BLOB_HEADER_LEN: usize = 8;

    extern "C" {
        fn csops(
            pid: libc::pid_t,
            ops: libc::c_uint,
            useraddr: *mut libc::c_void,
            usersize: libc::size_t,
        ) -> libc::c_int;
    }

    let mut buf = vec![0u8; 64 * 1024];
    // SAFETY: `csops` writes at most `buf.len()` bytes into our stack/heap buffer for `getpid()`.
    let rc = unsafe {
        csops(
            libc::getpid(),
            CS_OPS_ENTITLEMENTS_BLOB,
            buf.as_mut_ptr().cast::<libc::c_void>(),
            buf.len(),
        )
    };
    if rc != 0 || buf.len() < BLOB_HEADER_LEN {
        return None;
    }

    let magic = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]);
    let blob_len = u32::from_be_bytes([buf[4], buf[5], buf[6], buf[7]]) as usize;
    if magic != CSMAGIC_EMBEDDED_ENTITLEMENTS || blob_len <= BLOB_HEADER_LEN || blob_len > buf.len()
    {
        return None;
    }

    let xml_bytes = &buf[BLOB_HEADER_LEN..blob_len];
    let end = xml_bytes
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(xml_bytes.len());
    String::from_utf8(xml_bytes[..end].to_vec()).ok()
}

#[cfg(not(target_os = "macos"))]
fn query_process_entitlements_plist() -> Option<String> {
    None
}

/// Detect whether the current host and process support macOS 26.4+ `x18` register ABI toggling.
pub fn detect_x18_abi_support() -> X18AbiSupport {
    let host_arch = std::env::consts::ARCH.to_string();
    let is_aarch64_host = cfg!(target_arch = "aarch64");
    let os_version = query_macos_product_version();
    let (os_major, os_minor, os_patch) = os_version
        .as_deref()
        .and_then(parse_macos_version)
        .unwrap_or((0, 0, 0));
    let os_supports_toggle =
        cfg!(target_os = "macos") && is_macos_x18_capable(os_major, os_minor);

    let matched_entitlements = query_process_entitlements_plist()
        .map(|xml| parse_x18_entitlement_plist(&xml))
        .unwrap_or_default();
    let entitlement_present = !matched_entitlements.is_empty();

    X18AbiSupport {
        host_arch,
        is_aarch64_host,
        os_version,
        os_major,
        os_minor,
        os_patch,
        os_supports_toggle,
        entitlement_present,
        matched_entitlements,
    }
}

/// Register operand role where `x18`/`w18` was observed in an AArch64 instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum X18OperandRole {
    RdOrRt,
    Rn,
    Rm,
    Rt2OrRa,
}

/// Single detected reference to the `x18`/`w18` register inside an AArch64 `.text` segment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct X18Reference {
    pub offset: usize,
    pub vaddr: u64,
    pub instruction: u32,
    pub role: X18OperandRole,
    pub is_shadow_call_stack: bool,
}

/// Summary report from statically scanning executable AArch64 code for `x18` register usage.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct X18ScanReport {
    pub instructions_scanned: usize,
    pub hits: Vec<X18Reference>,
    pub has_shadow_call_stack: bool,
}

impl X18ScanReport {
    /// True if any instruction in the scanned `.text` code references `x18` / `w18`.
    pub fn uses_x18(&self) -> bool {
        !self.hits.is_empty()
    }

    /// Merge another segment scan report into this aggregate report.
    pub fn merge(&mut self, other: X18ScanReport) {
        self.instructions_scanned += other.instructions_scanned;
        self.has_shadow_call_stack |= other.has_shadow_call_stack;
        self.hits.extend(other.hits);
    }
}

const REG_X18: u32 = 18;
/// Clang AArch64 ShadowCallStack prologue: `STR x30, [x18], #8`.
pub const INSN_SCS_PUSH_X30_X18: u32 = 0xf800_865e;
/// Clang AArch64 ShadowCallStack epilogue: `LDR x30, [x18, #-8]!`.
pub const INSN_SCS_POP_X30_X18: u32 = 0xf85f_8e5e;

/// Statically decode 32-bit little-endian AArch64 instructions and report all references to `x18`/`w18`.
pub fn scan_aarch64_x18_usage(code: &[u8], base_vaddr: u64) -> X18ScanReport {
    let mut report = X18ScanReport::default();
    let chunks = code.chunks_exact(4);
    for (idx, chunk) in chunks.enumerate() {
        let insn = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        report.instructions_scanned += 1;

        let offset = idx * 4;
        let vaddr = base_vaddr.wrapping_add(offset as u64);
        let is_scs = insn == INSN_SCS_PUSH_X30_X18 || insn == INSN_SCS_POP_X30_X18;

        if let Some(role) = decode_x18_role(insn) {
            if is_scs {
                report.has_shadow_call_stack = true;
            }
            report.hits.push(X18Reference {
                offset,
                vaddr,
                instruction: insn,
                role,
                is_shadow_call_stack: is_scs,
            });
        }
    }
    report
}

/// Inspect the ARMv8-A top-level instruction encoding group (`bits [28:25]`) and return the
/// operand role if `x18`/`w18` is referenced as a general-purpose register.
fn decode_x18_role(insn: u32) -> Option<X18OperandRole> {
    let op0 = (insn >> 25) & 0x0f;
    let rd = insn & 0x1f;
    let rn = (insn >> 5) & 0x1f;
    let rt2_or_ra = (insn >> 10) & 0x1f;
    let rm = (insn >> 16) & 0x1f;

    match op0 {
        // 100x: Data Processing — Immediate
        0b1000 | 0b1001 => {
            let dp_op0 = (insn >> 23) & 0x07;
            match dp_op0 {
                // PC-rel addressing (ADR/ADRP): Rd only
                0b000 | 0b001 => (rd == REG_X18).then_some(X18OperandRole::RdOrRt),
                // Add/Subtract (immediate) & Logical (immediate) & Bitfield: Rd, Rn
                0b010 | 0b011 | 0b100 | 0b110 => {
                    if rd == REG_X18 {
                        Some(X18OperandRole::RdOrRt)
                    } else if rn == REG_X18 {
                        Some(X18OperandRole::Rn)
                    } else {
                        None
                    }
                }
                // Move wide (MOVN/MOVZ/MOVK): Rd only
                0b101 => (rd == REG_X18).then_some(X18OperandRole::RdOrRt),
                // Extract (EXTR): Rd, Rn, Rm
                0b111 => {
                    if rd == REG_X18 {
                        Some(X18OperandRole::RdOrRt)
                    } else if rn == REG_X18 {
                        Some(X18OperandRole::Rn)
                    } else if rm == REG_X18 {
                        Some(X18OperandRole::Rm)
                    } else {
                        None
                    }
                }
                _ => None,
            }
        }

        // 101x: Branches, Exception Generating and System Instructions
        0b1010 | 0b1011 => {
            // Unconditional branch (register): BR / BLR / RET / ERET / DRPS -> op0=1101011
            if (insn & 0xfe00_0000) == 0xd600_0000 {
                let opc = (insn >> 21) & 0x0f;
                if opc <= 0b0010 && rn == REG_X18 {
                    return Some(X18OperandRole::Rn);
                }
                return None;
            }
            // Compare and branch (immediate): CBZ / CBNZ (bits [30:25] = 011010)
            if (insn & 0x7e00_0000) == 0x3400_0000 {
                return (rd == REG_X18).then_some(X18OperandRole::RdOrRt);
            }
            // Test and branch (immediate): TBZ / TBNZ (bits [30:25] = 011011)
            if (insn & 0x7e00_0000) == 0x3600_0000 {
                return (rd == REG_X18).then_some(X18OperandRole::RdOrRt);
            }
            // System register move: MRS (0xd53xxxxx) / MSR register (0xd51xxxxx)
            if (insn & 0xffd0_0000) == 0xd510_0000 || (insn & 0xffd0_0000) == 0xd530_0000 {
                return (rd == REG_X18).then_some(X18OperandRole::RdOrRt);
            }
            // B / BL / B.cond / NOP / SVC / BRK do not reference GPR x18.
            None
        }

        // x1x0: Loads and Stores
        0b0100 | 0b0110 | 0b1100 | 0b1110 => {
            let is_simd = ((insn >> 26) & 1) == 1;
            let op1 = (insn >> 28) & 0x03;
            let op2 = (insn >> 23) & 0x03;

            // Load register (literal): op1=xx, bit29=0, bit27=1, bit24=0 -> bits[29:24] == 011000 (0x18) or 011100
            if (insn & 0x3b00_0000) == 0x1800_0000 {
                return (!is_simd && rd == REG_X18).then_some(X18OperandRole::RdOrRt);
            }

            // Load/Store Pair (LDP/STP/LDNP/STNP): bits [29:27] == 0b101
            if ((insn >> 27) & 0x07) == 0b101 {
                if rn == REG_X18 {
                    return Some(X18OperandRole::Rn);
                }
                if !is_simd {
                    if rd == REG_X18 {
                        return Some(X18OperandRole::RdOrRt);
                    }
                    if rt2_or_ra == REG_X18 {
                        return Some(X18OperandRole::Rt2OrRa);
                    }
                }
                return None;
            }

            // Load/Store Register (unscaled, pre/post-index, unsigned offset, register offset):
            // bits [29:27] == 0b111
            if ((insn >> 27) & 0x07) == 0b111 {
                if rn == REG_X18 {
                    return Some(X18OperandRole::Rn);
                }
                if !is_simd && rd == REG_X18 {
                    return Some(X18OperandRole::RdOrRt);
                }
                // Register offset form: bit 24 == 0, bit 21 == 1, bits [11:10] == 10
                if ((insn >> 24) & 1) == 0 && ((insn >> 21) & 1) == 1 && ((insn >> 10) & 0x3) == 0x2
                {
                    if rm == REG_X18 {
                        return Some(X18OperandRole::Rm);
                    }
                }
                return None;
            }

            // Load/Store Exclusive / Atomics (op1 == 0b00 or bit29=0, bit27=0)
            if op1 == 0 && !is_simd {
                if rn == REG_X18 {
                    return Some(X18OperandRole::Rn);
                }
                if rd == REG_X18 {
                    return Some(X18OperandRole::RdOrRt);
                }
                if op2 != 0 && rm == REG_X18 {
                    return Some(X18OperandRole::Rm);
                }
            }
            None
        }

        // x101: Data Processing — Register
        0b0101 | 0b1101 => {
            if rd == REG_X18 {
                return Some(X18OperandRole::RdOrRt);
            }
            if rn == REG_X18 {
                return Some(X18OperandRole::Rn);
            }
            // Data-processing (1 source): bit28=1, bit24=1, bit21=0, bits[20:16]=0 -> no Rm
            let is_one_src =
                ((insn >> 28) & 1) == 1 && ((insn >> 24) & 1) == 1 && ((insn >> 21) & 1) == 0;
            if !is_one_src && rm == REG_X18 {
                return Some(X18OperandRole::Rm);
            }
            // Data-processing (3 source, e.g. MADD/MSUB/SMADDL): bit28=0, bit24=1 -> Ra in [14:10]
            let is_three_src = ((insn >> 28) & 1) == 0 && ((insn >> 24) & 1) == 1;
            if is_three_src && rt2_or_ra == REG_X18 {
                return Some(X18OperandRole::Rt2OrRa);
            }
            None
        }

        // x111: Scalar Floating-Point and Advanced SIMD (only check GPR<->FP moves/conversions)
        0b0111 | 0b1111 => {
            // Conversion / FMOV between FP and GPR: bits [28:24] == 0b11110, bit21 == 1, bits[15:10] == 000000
            if (insn & 0x1f20_fc00) == 0x1e20_0000 {
                let opcode = (insn >> 16) & 0x07;
                // Integer -> FP uses Rn as GPR; FP -> Integer uses Rd as GPR
                let gpr_in_rn = matches!(opcode, 0b010 | 0b011 | 0b111);
                if gpr_in_rn && rn == REG_X18 {
                    return Some(X18OperandRole::Rn);
                }
                if !gpr_in_rn && rd == REG_X18 {
                    return Some(X18OperandRole::RdOrRt);
                }
            }
            None
        }

        _ => None,
    }
}

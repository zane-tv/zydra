//! Clean-room ARM64 (`EM_AARCH64`, `ET_DYN`) ELF shared library loader,
//! relocation engine, and macOS 26.4+ `x18` ABI detector / static scanner.

pub mod mapped;
pub mod x18;

pub use mapped::{
    align_down, align_up, host_page_size, MappedRegion, SegmentProtection, PF_R, PF_W, PF_X,
};
pub use x18::{
    detect_x18_abi_support, is_macos_x18_capable, parse_macos_version,
    parse_x18_entitlement_plist, scan_aarch64_x18_usage, X18AbiSupport, X18OperandRole,
    X18Reference, X18ScanReport, INSN_SCS_POP_X30_X18, INSN_SCS_PUSH_X30_X18,
};

use goblin::elf::dynamic::{
    DT_FINI, DT_FINI_ARRAY, DT_FINI_ARRAYSZ, DT_INIT, DT_INIT_ARRAY, DT_INIT_ARRAYSZ, DT_JMPREL,
    DT_NEEDED, DT_PLTRELSZ, DT_RELA, DT_RELASZ, DT_SONAME, DT_STRTAB, DT_SYMTAB,
};
use goblin::elf::header::{
    EI_CLASS, EI_DATA, ELFCLASS32, ELFCLASS64, ELFDATA2LSB, ELFMAG, EM_AARCH64, EM_ARM, EM_X86_64,
    ET_DYN,
};
use goblin::elf::program_header::PT_LOAD;
use goblin::elf::reloc::{
    R_AARCH64_ABS64, R_AARCH64_GLOB_DAT, R_AARCH64_JUMP_SLOT, R_AARCH64_NONE, R_AARCH64_RELATIVE,
};
use goblin::elf::section_header::SHN_UNDEF;
use goblin::elf::sym::{STB_LOCAL, STB_WEAK};
use goblin::elf::Elf;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use zydra_abi::ElfLoader;
use zydra_types::{ZydraError, ZydraResult};

/// Pluggable external symbol resolver (e.g., Bionic libc/system library shims).
pub trait SymbolResolver: Send + Sync {
    /// Resolve a symbol address by optional library soname and symbol name.
    fn resolve_symbol(&self, soname: Option<&str>, symbol: &str) -> Option<usize>;
}

/// Simple map-backed [`SymbolResolver`] useful for shims and unit tests.
#[derive(Debug, Default, Clone)]
pub struct MapSymbolResolver {
    global: HashMap<String, usize>,
    scoped: HashMap<String, HashMap<String, usize>>,
}

impl MapSymbolResolver {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert_global(&mut self, symbol: impl Into<String>, addr: usize) -> &mut Self {
        self.global.insert(symbol.into(), addr);
        self
    }

    pub fn insert_in_library(
        &mut self,
        soname: impl Into<String>,
        symbol: impl Into<String>,
        addr: usize,
    ) -> &mut Self {
        let soname = soname.into();
        let symbol = symbol.into();
        self.global.entry(symbol.clone()).or_insert(addr);
        self.scoped.entry(soname).or_default().insert(symbol, addr);
        self
    }
}

impl SymbolResolver for MapSymbolResolver {
    fn resolve_symbol(&self, soname: Option<&str>, symbol: &str) -> Option<usize> {
        if let Some(lib) = soname {
            if let Some(addr) = self.scoped.get(lib).and_then(|m| m.get(symbol)) {
                return Some(*addr);
            }
        }
        self.global.get(symbol).copied()
    }
}

/// Parsed `PT_DYNAMIC` metadata for a loaded ARM64 shared library.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DynamicInfo {
    pub soname: Option<String>,
    pub needed: Vec<String>,
    pub init_addr: Option<u64>,
    pub init_array: Vec<u64>,
    pub fini_addr: Option<u64>,
    pub fini_array: Vec<u64>,
    pub symtab_vaddr: Option<u64>,
    pub strtab_vaddr: Option<u64>,
    pub rela_vaddr: Option<u64>,
    pub relasz: u64,
    pub jmprel_vaddr: Option<u64>,
    pub pltrelsz: u64,
}

/// A loaded, relocated, and memory-protected ARM64 shared object.
#[derive(Debug)]
pub struct LoadedLibrary {
    soname: String,
    region: MappedRegion,
    dynamic: DynamicInfo,
    exports: HashMap<String, usize>,
    relocations_applied: usize,
    x18_scan: X18ScanReport,
}

impl LoadedLibrary {
    pub fn soname(&self) -> &str {
        &self.soname
    }

    pub fn base_addr(&self) -> usize {
        self.region.base_addr()
    }

    pub fn load_bias(&self) -> u64 {
        self.region.load_bias()
    }

    pub fn mapped_size(&self) -> usize {
        self.region.size()
    }

    pub fn exec_protected(&self) -> bool {
        self.region.exec_protected()
    }

    pub fn dynamic(&self) -> &DynamicInfo {
        &self.dynamic
    }

    pub fn exports(&self) -> &HashMap<String, usize> {
        &self.exports
    }

    pub fn resolve_export(&self, symbol: &str) -> Option<usize> {
        self.exports.get(symbol).copied()
    }

    pub fn relocations_applied(&self) -> usize {
        self.relocations_applied
    }

    pub fn x18_scan(&self) -> &X18ScanReport {
        &self.x18_scan
    }

    /// Read a little-endian `u64` at an ELF virtual address inside this loaded library.
    pub fn read_u64_at_vaddr(&self, vaddr: u64) -> ZydraResult<u64> {
        self.region.read_u64_le(vaddr)
    }

    /// Read raw bytes at an ELF virtual address inside this loaded library.
    pub fn read_bytes_at_vaddr(&self, vaddr: u64, len: usize) -> ZydraResult<&[u8]> {
        self.region.read_bytes(vaddr, len)
    }
}

/// Clean-room ARM64 (`EM_AARCH64`, 64-bit little-endian, `ET_DYN`) ELF shared library loader.
pub struct Arm64ElfLoader {
    libraries: HashMap<String, LoadedLibrary>,
    load_order: Vec<String>,
    resolver: Option<Arc<dyn SymbolResolver>>,
    x18_support: X18AbiSupport,
}

impl Default for Arm64ElfLoader {
    fn default() -> Self {
        Self::new()
    }
}

impl Arm64ElfLoader {
    /// Create a new loader without an external symbol resolver.
    pub fn new() -> Self {
        Self {
            libraries: HashMap::new(),
            load_order: Vec::new(),
            resolver: None,
            x18_support: detect_x18_abi_support(),
        }
    }

    /// Create a new loader backed by a pluggable external symbol resolver (e.g. `BionicRuntime`).
    pub fn with_resolver(resolver: Arc<dyn SymbolResolver>) -> Self {
        Self {
            libraries: HashMap::new(),
            load_order: Vec::new(),
            resolver: Some(resolver),
            x18_support: detect_x18_abi_support(),
        }
    }

    /// Install or replace the external symbol resolver.
    pub fn set_resolver(&mut self, resolver: Arc<dyn SymbolResolver>) {
        self.resolver = Some(resolver);
    }

    /// Detailed macOS 26.4+ `x18` ABI toggle probe results for this host/process.
    pub fn x18_support(&self) -> &X18AbiSupport {
        &self.x18_support
    }

    /// Inspect a loaded library by soname.
    pub fn get_library(&self, soname: &str) -> Option<&LoadedLibrary> {
        self.libraries.get(soname)
    }

    /// Unload a library by soname, releasing its `mmap`ped virtual address space via `Drop`.
    pub fn unload_library(&mut self, soname: &str) -> bool {
        if self.libraries.remove(soname).is_some() {
            self.load_order.retain(|name| name != soname);
            true
        } else {
            false
        }
    }

    /// Resolve a symbol across already-loaded libraries and the pluggable external resolver.
    fn resolve_imported_symbol(
        &self,
        needed_libs: &[String],
        symbol: &str,
        local_exports: &HashMap<String, usize>,
    ) -> Option<usize> {
        // 1. Check already-loaded libraries in load order (global ELF namespace).
        for lib_name in &self.load_order {
            if let Some(addr) = self
                .libraries
                .get(lib_name)
                .and_then(|lib| lib.resolve_export(symbol))
            {
                return Some(addr);
            }
        }

        // 2. Check pluggable external resolver scoped to DT_NEEDED dependencies first, then global.
        if let Some(resolver) = &self.resolver {
            for dep in needed_libs {
                if let Some(addr) = resolver.resolve_symbol(Some(dep.as_str()), symbol) {
                    return Some(addr);
                }
            }
            if let Some(addr) = resolver.resolve_symbol(None, symbol) {
                return Some(addr);
            }
        }

        // 3. Fall back to definitions exported by the library currently being loaded.
        local_exports.get(symbol).copied()
    }
}

fn validate_arm64_et_dyn(elf_bytes: &[u8]) -> ZydraResult<Elf<'_>> {
    if elf_bytes.len() < 64 || &elf_bytes[0..4] != ELFMAG {
        return Err(ZydraError::Format(
            "invalid ELF image: missing 0x7fELF magic header".into(),
        ));
    }

    let elf = Elf::parse(elf_bytes)
        .map_err(|e| ZydraError::Format(format!("failed to parse ELF binary: {e}")))?;

    let class = elf.header.e_ident[EI_CLASS];
    if class != ELFCLASS64 {
        let label = match class {
            ELFCLASS32 => "32-bit ELF (ELFCLASS32)",
            other => return Err(ZydraError::Format(format!(
                "unsupported ELF class {other}: expected 64-bit ARM64 ELF"
            ))),
        };
        return Err(ZydraError::Format(format!(
            "unsupported {label}: Zydra only loads 64-bit ARM64 (arm64-v8a) shared libraries"
        )));
    }

    let endian = elf.header.e_ident[EI_DATA];
    if endian != ELFDATA2LSB {
        return Err(ZydraError::Format(format!(
            "unsupported ELF endianness {endian}: expected little-endian (ELFDATA2LSB)"
        )));
    }

    let machine = elf.header.e_machine;
    if machine != EM_AARCH64 {
        let arch_name = match machine {
            EM_ARM => "ARM32 (EM_ARM)",
            EM_X86_64 => "x86_64 (EM_X86_64)",
            other => {
                return Err(ZydraError::Format(format!(
                    "unsupported ELF machine {other}: expected EM_AARCH64 ({EM_AARCH64})"
                )));
            }
        };
        return Err(ZydraError::Format(format!(
            "unsupported ELF architecture {arch_name}: expected EM_AARCH64 (arm64-v8a)"
        )));
    }

    if elf.header.e_type != ET_DYN {
        return Err(ZydraError::Format(format!(
            "unsupported ELF object type {}: expected ET_DYN ({ET_DYN}) shared library",
            elf.header.e_type
        )));
    }

    Ok(elf)
}

fn parse_dynamic_info(elf: &Elf<'_>, load_bias: u64) -> DynamicInfo {
    let mut info = DynamicInfo {
        soname: elf.soname.map(ToOwned::to_owned),
        needed: elf.libraries.iter().map(|s| (*s).to_string()).collect(),
        ..DynamicInfo::default()
    };

    if let Some(dynamic) = &elf.dynamic {
        let mut init_array_vaddr: Option<u64> = None;
        let mut init_arraysz: u64 = 0;
        let mut fini_array_vaddr: Option<u64> = None;
        let mut fini_arraysz: u64 = 0;

        for entry in &dynamic.dyns {
            match entry.d_tag {
                DT_NEEDED => {
                    if let Some(name) = elf.dynstrtab.get_at(entry.d_val as usize) {
                        if !info.needed.iter().any(|existing| existing == name) {
                            info.needed.push(name.to_string());
                        }
                    }
                }
                DT_SONAME => {
                    if info.soname.is_none() {
                        if let Some(name) = elf.dynstrtab.get_at(entry.d_val as usize) {
                            info.soname = Some(name.to_string());
                        }
                    }
                }
                DT_INIT if entry.d_val != 0 => {
                    info.init_addr = Some(load_bias.wrapping_add(entry.d_val));
                }
                DT_INIT_ARRAY if entry.d_val != 0 => {
                    init_array_vaddr = Some(entry.d_val);
                }
                DT_INIT_ARRAYSZ => {
                    init_arraysz = entry.d_val;
                }
                DT_FINI if entry.d_val != 0 => {
                    info.fini_addr = Some(load_bias.wrapping_add(entry.d_val));
                }
                DT_FINI_ARRAY if entry.d_val != 0 => {
                    fini_array_vaddr = Some(entry.d_val);
                }
                DT_FINI_ARRAYSZ => {
                    fini_arraysz = entry.d_val;
                }
                DT_SYMTAB => {
                    info.symtab_vaddr = Some(entry.d_val);
                }
                DT_STRTAB => {
                    info.strtab_vaddr = Some(entry.d_val);
                }
                DT_RELA => {
                    info.rela_vaddr = Some(entry.d_val);
                }
                DT_RELASZ => {
                    info.relasz = entry.d_val;
                }
                DT_JMPREL => {
                    info.jmprel_vaddr = Some(entry.d_val);
                }
                DT_PLTRELSZ => {
                    info.pltrelsz = entry.d_val;
                }
                _ => {}
            }
        }

        // Preserve array vaddrs temporarily via counts (populated after relocations).
        if let Some(vaddr) = init_array_vaddr {
            let count = (init_arraysz / 8) as usize;
            info.init_array = (0..count)
                .map(|i| vaddr.wrapping_add((i * 8) as u64))
                .collect();
        }
        if let Some(vaddr) = fini_array_vaddr {
            let count = (fini_arraysz / 8) as usize;
            info.fini_array = (0..count)
                .map(|i| vaddr.wrapping_add((i * 8) as u64))
                .collect();
        }
    }

    info
}

impl ElfLoader for Arm64ElfLoader {
    fn load_library(&mut self, soname: &str, elf_bytes: &[u8]) -> ZydraResult<u64> {
        if let Some(existing) = self.libraries.get(soname) {
            return Ok(existing.base_addr() as u64);
        }

        let elf = validate_arm64_et_dyn(elf_bytes)?;

        // 1. Inspect PT_LOAD segments and compute page-aligned mapping span.
        let load_segments: Vec<_> = elf
            .program_headers
            .iter()
            .filter(|ph| ph.p_type == PT_LOAD)
            .collect();

        if load_segments.is_empty() {
            return Err(ZydraError::Format(format!(
                "ELF `{soname}` has no PT_LOAD segments"
            )));
        }

        let page_size = host_page_size();
        let page_size_u64 = page_size as u64;

        let mut min_vaddr = u64::MAX;
        let mut max_vaddr = 0u64;
        let mut protections = Vec::with_capacity(load_segments.len());

        for ph in &load_segments {
            if ph.p_filesz > ph.p_memsz {
                return Err(ZydraError::Format(format!(
                    "ELF `{soname}` PT_LOAD segment has p_filesz (0x{:x}) > p_memsz (0x{:x})",
                    ph.p_filesz, ph.p_memsz
                )));
            }
            let file_end = ph.p_offset.checked_add(ph.p_filesz).ok_or_else(|| {
                ZydraError::Format(format!("ELF `{soname}` PT_LOAD file offset overflow"))
            })?;
            if file_end > elf_bytes.len() as u64 {
                return Err(ZydraError::Format(format!(
                    "ELF `{soname}` PT_LOAD segment [0x{:x}..0x{file_end:x}] exceeds file length 0x{:x}",
                    ph.p_offset,
                    elf_bytes.len()
                )));
            }

            let seg_min = align_down(ph.p_vaddr, page_size_u64);
            let seg_end_raw = ph.p_vaddr.checked_add(ph.p_memsz).ok_or_else(|| {
                ZydraError::Format(format!("ELF `{soname}` PT_LOAD vaddr overflow"))
            })?;
            let seg_max = align_up(seg_end_raw, page_size_u64).ok_or_else(|| {
                ZydraError::Format(format!("ELF `{soname}` PT_LOAD end alignment overflow"))
            })?;

            min_vaddr = min_vaddr.min(seg_min);
            max_vaddr = max_vaddr.max(seg_max);
            protections.push(SegmentProtection {
                vaddr: ph.p_vaddr,
                memsz: ph.p_memsz,
                flags: ph.p_flags,
            });
        }

        let total_span = max_vaddr.checked_sub(min_vaddr).ok_or_else(|| {
            ZydraError::Format(format!("ELF `{soname}` has invalid PT_LOAD range"))
        })?;
        let total_size = usize::try_from(total_span).map_err(|_| {
            ZydraError::Format(format!("ELF `{soname}` mapping size overflows usize"))
        })?;

        // 2. Map contiguous RW memory and copy PT_LOAD segment contents (BSS stays zeroed).
        let mut region = MappedRegion::allocate(min_vaddr, total_size, page_size)?;
        let load_bias = region.load_bias();

        let mut x18_scan = X18ScanReport::default();

        for ph in &load_segments {
            if ph.p_filesz > 0 {
                let start = ph.p_offset as usize;
                let end = start + ph.p_filesz as usize;
                let seg_bytes = &elf_bytes[start..end];
                region.write_bytes(ph.p_vaddr, seg_bytes)?;

                // Scan executable (.text / PF_X) bytes for `x18` register references.
                if (ph.p_flags & PF_X) != 0 {
                    x18_scan.merge(scan_aarch64_x18_usage(seg_bytes, ph.p_vaddr));
                }
            }
        }

        if x18_scan.uses_x18() && !self.x18_support.is_supported() {
            tracing::warn!(
                soname,
                x18_hits = x18_scan.hits.len(),
                shadow_call_stack = x18_scan.has_shadow_call_stack,
                os_capable = self.x18_support.is_os_capable(),
                entitled = self.x18_support.entitlement_present,
                "ARM64 library references x18 without active macOS 26.4+ x18 entitlement"
            );
        }

        // 3. Parse PT_DYNAMIC and collect exported symbol addresses.
        let mut dynamic = parse_dynamic_info(&elf, load_bias);
        let mut exports = HashMap::new();

        for sym in elf.dynsyms.iter() {
            if sym.st_shndx == SHN_UNDEF as usize || sym.st_value == 0 {
                continue;
            }
            if sym.st_bind() == STB_LOCAL {
                continue;
            }
            if let Some(name) = elf.dynstrtab.get_at(sym.st_name) {
                if !name.is_empty() {
                    let host_addr = load_bias.wrapping_add(sym.st_value) as usize;
                    exports.insert(name.to_string(), host_addr);
                }
            }
        }

        // Also index static symbols if present and not already exported (helps stripped/minimal ELFs).
        for sym in elf.syms.iter() {
            if sym.st_shndx == SHN_UNDEF as usize || sym.st_value == 0 {
                continue;
            }
            if sym.st_bind() == STB_LOCAL {
                continue;
            }
            if let Some(name) = elf.strtab.get_at(sym.st_name) {
                if !name.is_empty() {
                    let host_addr = load_bias.wrapping_add(sym.st_value) as usize;
                    exports.entry(name.to_string()).or_insert(host_addr);
                }
            }
        }

        // 4. Apply AArch64 dynamic and PLT relocations while pages are still writable.
        let mut relocations_applied = 0usize;
        let all_relocs = elf.dynrelas.iter().chain(elf.pltrelocs.iter());

        for reloc in all_relocs {
            let addend = reloc.r_addend.unwrap_or(0);
            match reloc.r_type {
                R_AARCH64_NONE => continue,
                R_AARCH64_RELATIVE => {
                    let value = load_bias.wrapping_add_signed(addend);
                    region.write_u64_le(reloc.r_offset, value)?;
                    relocations_applied += 1;
                }
                R_AARCH64_GLOB_DAT | R_AARCH64_JUMP_SLOT | R_AARCH64_ABS64 => {
                    let sym = elf.dynsyms.get(reloc.r_sym).ok_or_else(|| {
                        ZydraError::Format(format!(
                            "ELF `{soname}` relocation references out-of-bounds symbol index {}",
                            reloc.r_sym
                        ))
                    })?;
                    let sym_name = elf.dynstrtab.get_at(sym.st_name).unwrap_or("");
                    let sym_addr = if sym.st_bind() == STB_LOCAL && sym.st_shndx != SHN_UNDEF as usize
                    {
                        Some(load_bias.wrapping_add(sym.st_value) as usize)
                    } else if sym_name.is_empty() {
                        if sym.st_shndx != SHN_UNDEF as usize {
                            Some(load_bias.wrapping_add(sym.st_value) as usize)
                        } else {
                            None
                        }
                    } else {
                        self.resolve_imported_symbol(&dynamic.needed, sym_name, &exports)
                    };

                    let resolved = match sym_addr {
                        Some(addr) => addr as u64,
                        None if sym.st_bind() == STB_WEAK => 0,
                        None => {
                            return Err(ZydraError::Runtime(format!(
                                "unresolved symbol `{sym_name}` while relocating `{soname}`"
                            )));
                        }
                    };

                    let value = resolved.wrapping_add_signed(addend);
                    region.write_u64_le(reloc.r_offset, value)?;
                    relocations_applied += 1;
                }
                other => {
                    return Err(ZydraError::Format(format!(
                        "unsupported AArch64 relocation type {other} at offset 0x{:x} in `{soname}`",
                        reloc.r_offset
                    )));
                }
            }
        }

        // Read final relocated function pointers from DT_INIT_ARRAY / DT_FINI_ARRAY.
        let mut init_ptrs = Vec::with_capacity(dynamic.init_array.len());
        for entry_vaddr in &dynamic.init_array {
            if let Ok(ptr) = region.read_u64_le(*entry_vaddr) {
                if ptr != 0 {
                    init_ptrs.push(ptr);
                }
            }
        }
        dynamic.init_array = init_ptrs;

        let mut fini_ptrs = Vec::with_capacity(dynamic.fini_array.len());
        for entry_vaddr in &dynamic.fini_array {
            if let Ok(ptr) = region.read_u64_le(*entry_vaddr) {
                if ptr != 0 {
                    fini_ptrs.push(ptr);
                }
            }
        }
        dynamic.fini_array = fini_ptrs;

        // 5. Transition page protections via `mprotect` after relocations complete.
        region.apply_protections(&protections)?;

        let base_addr = region.base_addr() as u64;
        let canonical_name = soname.to_string();

        self.libraries.insert(
            canonical_name.clone(),
            LoadedLibrary {
                soname: canonical_name.clone(),
                region,
                dynamic,
                exports,
                relocations_applied,
                x18_scan,
            },
        );
        self.load_order.push(canonical_name);

        Ok(base_addr)
    }

    fn resolve_symbol(&self, soname: Option<&str>, symbol: &str) -> Option<usize> {
        if let Some(name) = soname {
            if let Some(addr) = self
                .libraries
                .get(name)
                .and_then(|lib| lib.resolve_export(symbol))
            {
                return Some(addr);
            }
            return self
                .resolver
                .as_ref()
                .and_then(|r| r.resolve_symbol(Some(name), symbol));
        }

        for name in &self.load_order {
            if let Some(addr) = self
                .libraries
                .get(name)
                .and_then(|lib| lib.resolve_export(symbol))
            {
                return Some(addr);
            }
        }

        self.resolver
            .as_ref()
            .and_then(|r| r.resolve_symbol(None, symbol))
    }

    fn loaded_libraries(&self) -> Vec<String> {
        self.load_order.clone()
    }

    fn supports_x18_abi_toggle(&self) -> bool {
        self.x18_support.is_supported()
    }
}

/// Summary snapshot of loaded libraries & exported symbol counts (useful for diagnostics).
pub fn summarize_loaded_libraries(loader: &Arm64ElfLoader) -> BTreeMap<String, usize> {
    loader
        .loaded_libraries()
        .into_iter()
        .filter_map(|name| {
            loader
                .get_library(&name)
                .map(|lib| (name, lib.exports().len()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use goblin::elf::program_header::PT_DYNAMIC;

    /// Build a minimal, spec-compliant 64-bit little-endian ARM64 `ET_DYN` ELF shared library
    /// in memory with:
    /// - Two `PT_LOAD` segments (RX code segment + RW data/GOT/dynamic segment)
    /// - One `PT_DYNAMIC` segment (`DT_NEEDED`, `DT_HASH`, `DT_STRTAB`, `DT_STRSZ`, `DT_SYMTAB`,
    ///   `DT_SYMENT`, `DT_RELA`, `DT_RELASZ`, `DT_RELAENT`, `DT_JMPREL`, `DT_PLTRELSZ`, `DT_PLTREL`,
    ///   `DT_INIT_ARRAY`, `DT_INIT_ARRAYSZ`)
    /// - Exported symbol `zydra_add_one` and imported symbol `external_hook`
    /// - `R_AARCH64_RELATIVE`, `R_AARCH64_GLOB_DAT`, `R_AARCH64_JUMP_SLOT`, and `R_AARCH64_ABS64`
    ///   relocations.
    struct TestElfLayout {
        bytes: Vec<u8>,
        export_vaddr: u64,
        relative_slot_vaddr: u64,
        relative_target_vaddr: u64,
        glob_dat_slot_vaddr: u64,
        jump_slot_vaddr: u64,
        abs64_slot_vaddr: u64,
        init_array_slot_vaddr: u64,
    }

    fn build_minimal_arm64_et_dyn(code_words: &[u32], include_imports: bool) -> TestElfLayout {
        // Use 0x4000 (16 KiB) segment separation so RX and RW live on distinct Apple Silicon pages.
        const SEG0_VADDR: u64 = 0x0000;
        const CODE_OFFSET: usize = 0x0200;
        const HASH_OFFSET: usize = 0x0400;
        const DYNSYM_OFFSET: usize = 0x0440;
        const DYNSTR_OFFSET: usize = 0x0500;
        const RELA_OFFSET: usize = 0x0600;
        const JMPREL_OFFSET: usize = 0x0700;
        const SEG0_FILESZ: usize = 0x0800;

        const SEG1_OFFSET: usize = 0x4000;
        const SEG1_VADDR: u64 = 0x4000;
        const DYNAMIC_OFFSET: usize = 0x4000;
        const GOT_OFFSET: usize = 0x4200;
        const INIT_ARRAY_OFFSET: usize = 0x4280;
        const SEG1_FILESZ: usize = 0x0400;
        const SEG1_MEMSZ: usize = 0x0600; // Includes 0x200 bytes of .bss

        const TOTAL_FILE_SIZE: usize = SEG1_OFFSET + SEG1_FILESZ;
        let mut buf = vec![0u8; TOTAL_FILE_SIZE];

        let write_u16 = |b: &mut [u8], off: usize, v: u16| {
            b[off..off + 2].copy_from_slice(&v.to_le_bytes());
        };
        let write_u32 = |b: &mut [u8], off: usize, v: u32| {
            b[off..off + 4].copy_from_slice(&v.to_le_bytes());
        };
        let write_u64 = |b: &mut [u8], off: usize, v: u64| {
            b[off..off + 8].copy_from_slice(&v.to_le_bytes());
        };
        let write_i64 = |b: &mut [u8], off: usize, v: i64| {
            b[off..off + 8].copy_from_slice(&v.to_le_bytes());
        };

        // --- ELF64 Header (64 bytes) ---
        buf[0..4].copy_from_slice(ELFMAG);
        buf[EI_CLASS] = ELFCLASS64;
        buf[EI_DATA] = ELFDATA2LSB;
        buf[6] = 1; // EV_CURRENT
        write_u16(&mut buf, 16, ET_DYN);
        write_u16(&mut buf, 18, EM_AARCH64);
        write_u32(&mut buf, 20, 1); // e_version
        write_u64(&mut buf, 24, CODE_OFFSET as u64); // e_entry
        write_u64(&mut buf, 32, 64); // e_phoff
        write_u64(&mut buf, 40, 0); // e_shoff (stripped shared object)
        write_u32(&mut buf, 48, 0); // e_flags
        write_u16(&mut buf, 52, 64); // e_ehsize
        write_u16(&mut buf, 54, 56); // e_phentsize
        write_u16(&mut buf, 56, 3); // e_phnum (2x PT_LOAD + 1x PT_DYNAMIC)
        write_u16(&mut buf, 58, 64); // e_shentsize
        write_u16(&mut buf, 60, 0); // e_shnum
        write_u16(&mut buf, 62, 0); // e_shstrndx

        // --- Program Headers (3 * 56 bytes starting at 64) ---
        let write_phdr = |b: &mut [u8],
                          idx: usize,
                          p_type: u32,
                          p_flags: u32,
                          p_offset: u64,
                          p_vaddr: u64,
                          p_filesz: u64,
                          p_memsz: u64,
                          p_align: u64| {
            let off = 64 + idx * 56;
            write_u32(b, off, p_type);
            write_u32(b, off + 4, p_flags);
            write_u64(b, off + 8, p_offset);
            write_u64(b, off + 16, p_vaddr);
            write_u64(b, off + 24, p_vaddr); // p_paddr
            write_u64(b, off + 32, p_filesz);
            write_u64(b, off + 40, p_memsz);
            write_u64(b, off + 48, p_align);
        };

        // PT_LOAD #0: RX (headers + code + dyn tables)
        write_phdr(
            &mut buf,
            0,
            PT_LOAD,
            PF_R | PF_X,
            0,
            SEG0_VADDR,
            SEG0_FILESZ as u64,
            SEG0_FILESZ as u64,
            0x4000,
        );

        // PT_LOAD #1: RW (dynamic + GOT + init_array + BSS)
        write_phdr(
            &mut buf,
            1,
            PT_LOAD,
            PF_R | PF_W,
            SEG1_OFFSET as u64,
            SEG1_VADDR,
            SEG1_FILESZ as u64,
            SEG1_MEMSZ as u64,
            0x4000,
        );

        // --- Machine code at CODE_OFFSET ---
        for (i, &word) in code_words.iter().enumerate() {
            write_u32(&mut buf, CODE_OFFSET + i * 4, word);
        }

        // --- .dynstr at DYNSTR_OFFSET ---
        let mut dynstr = vec![0u8]; // index 0 = ""
        let mut push_str = |s: &str| -> u32 {
            let off = dynstr.len() as u32;
            dynstr.extend_from_slice(s.as_bytes());
            dynstr.push(0);
            off
        };
        let str_soname = push_str("libsample.so");
        let str_needed = push_str("libc.so");
        let str_export = push_str("zydra_add_one");
        let str_import = push_str("external_hook");
        let str_import_plt = push_str("external_plt_fn");
        let dynstr_size = dynstr.len();
        buf[DYNSTR_OFFSET..DYNSTR_OFFSET + dynstr_size].copy_from_slice(&dynstr);

        // --- .dynsym at DYNSYM_OFFSET (4 entries * 24 bytes) ---
        // Index 0: STN_UNDEF (all zeros)
        // Index 1: exported `zydra_add_one` (STB_GLOBAL=1, STT_FUNC=2 -> st_info=0x12, st_shndx=1)
        let write_sym =
            |b: &mut [u8], idx: usize, st_name: u32, st_info: u8, st_shndx: u16, st_value: u64, st_size: u64| {
                let off = DYNSYM_OFFSET + idx * 24;
                write_u32(b, off, st_name);
                b[off + 4] = st_info;
                b[off + 5] = 0; // st_other
                write_u16(b, off + 6, st_shndx);
                write_u64(b, off + 8, st_value);
                write_u64(b, off + 16, st_size);
            };
        let export_vaddr = CODE_OFFSET as u64;
        write_sym(&mut buf, 1, str_export, 0x12, 1, export_vaddr, (code_words.len() * 4) as u64);
        write_sym(&mut buf, 2, str_import, 0x10, 0, 0, 0); // STB_GLOBAL, SHN_UNDEF
        write_sym(&mut buf, 3, str_import_plt, 0x12, 0, 0, 0); // STB_GLOBAL, STT_FUNC, SHN_UNDEF

        // --- SysV DT_HASH at HASH_OFFSET (nbucket=1, nchain=4) so goblin knows nsyms=4 ---
        write_u32(&mut buf, HASH_OFFSET, 1); // nbucket
        write_u32(&mut buf, HASH_OFFSET + 4, 4); // nchain == 4 symbols
        write_u32(&mut buf, HASH_OFFSET + 8, 1); // bucket[0] = 1
        write_u32(&mut buf, HASH_OFFSET + 12, 0); // chain[0]
        write_u32(&mut buf, HASH_OFFSET + 16, 2); // chain[1]
        write_u32(&mut buf, HASH_OFFSET + 20, 3); // chain[2]
        write_u32(&mut buf, HASH_OFFSET + 24, 0); // chain[3]

        // --- .rela.dyn at RELA_OFFSET (24 bytes per Elf64_Rela) ---
        let relative_slot_vaddr = GOT_OFFSET as u64;
        let relative_target_vaddr = export_vaddr;
        let glob_dat_slot_vaddr = (GOT_OFFSET + 8) as u64;
        let abs64_slot_vaddr = (GOT_OFFSET + 16) as u64;
        let jump_slot_vaddr = (GOT_OFFSET + 24) as u64;
        let init_array_slot_vaddr = INIT_ARRAY_OFFSET as u64;

        let write_rela = |b: &mut [u8], base: usize, idx: usize, r_offset: u64, sym: u32, r_type: u32, addend: i64| {
            let off = base + idx * 24;
            let r_info = ((sym as u64) << 32) | (r_type as u64);
            write_u64(b, off, r_offset);
            write_u64(b, off + 8, r_info);
            write_i64(b, off + 16, addend);
        };

        let mut rela_count = 0usize;
        // 1. R_AARCH64_RELATIVE pointing GOT[0] -> load_bias + export_vaddr
        write_rela(
            &mut buf,
            RELA_OFFSET,
            rela_count,
            relative_slot_vaddr,
            0,
            R_AARCH64_RELATIVE,
            relative_target_vaddr as i64,
        );
        rela_count += 1;

        // 2. R_AARCH64_RELATIVE relocating DT_INIT_ARRAY[0] -> load_bias + export_vaddr
        write_rela(
            &mut buf,
            RELA_OFFSET,
            rela_count,
            init_array_slot_vaddr,
            0,
            R_AARCH64_RELATIVE,
            export_vaddr as i64,
        );
        rela_count += 1;

        if include_imports {
            // 3. R_AARCH64_GLOB_DAT for symbol 2 (`external_hook`)
            write_rela(
                &mut buf,
                RELA_OFFSET,
                rela_count,
                glob_dat_slot_vaddr,
                2,
                R_AARCH64_GLOB_DAT,
                0,
            );
            rela_count += 1;

            // 4. R_AARCH64_ABS64 for symbol 2 (`external_hook`) + 0x10
            write_rela(
                &mut buf,
                RELA_OFFSET,
                rela_count,
                abs64_slot_vaddr,
                2,
                R_AARCH64_ABS64,
                0x10,
            );
            rela_count += 1;
        }
        let relasz = (rela_count * 24) as u64;

        // --- .rela.plt (DT_JMPREL) at JMPREL_OFFSET ---
        let mut plt_count = 0usize;
        if include_imports {
            write_rela(
                &mut buf,
                JMPREL_OFFSET,
                0,
                jump_slot_vaddr,
                3,
                R_AARCH64_JUMP_SLOT,
                0,
            );
            plt_count = 1;
        }
        let pltrelsz = (plt_count * 24) as u64;

        // --- PT_DYNAMIC table at DYNAMIC_OFFSET (16 bytes per Elf64_Dyn) ---
        let mut dyn_entries: Vec<(u64, u64)> = vec![
            (DT_NEEDED, str_needed as u64),
            (DT_SONAME, str_soname as u64),
            (goblin::elf::dynamic::DT_HASH, HASH_OFFSET as u64),
            (DT_STRTAB, DYNSTR_OFFSET as u64),
            (goblin::elf::dynamic::DT_STRSZ, dynstr_size as u64),
            (DT_SYMTAB, DYNSYM_OFFSET as u64),
            (goblin::elf::dynamic::DT_SYMENT, 24),
            (DT_RELA, RELA_OFFSET as u64),
            (DT_RELASZ, relasz),
            (goblin::elf::dynamic::DT_RELAENT, 24),
            (DT_INIT_ARRAY, init_array_slot_vaddr),
            (DT_INIT_ARRAYSZ, 8),
        ];
        if pltrelsz > 0 {
            dyn_entries.push((DT_JMPREL, JMPREL_OFFSET as u64));
            dyn_entries.push((DT_PLTRELSZ, pltrelsz));
            dyn_entries.push((goblin::elf::dynamic::DT_PLTREL, DT_RELA));
        }
        dyn_entries.push((goblin::elf::dynamic::DT_NULL, 0));

        for (idx, &(tag, val)) in dyn_entries.iter().enumerate() {
            let off = DYNAMIC_OFFSET + idx * 16;
            write_u64(&mut buf, off, tag);
            write_u64(&mut buf, off + 8, val);
        }
        let dyn_bytes_len = (dyn_entries.len() * 16) as u64;

        // PT_DYNAMIC program header (#2)
        write_phdr(
            &mut buf,
            2,
            PT_DYNAMIC,
            PF_R | PF_W,
            DYNAMIC_OFFSET as u64,
            DYNAMIC_OFFSET as u64,
            dyn_bytes_len,
            dyn_bytes_len,
            8,
        );

        TestElfLayout {
            bytes: buf,
            export_vaddr,
            relative_slot_vaddr,
            relative_target_vaddr,
            glob_dat_slot_vaddr,
            jump_slot_vaddr,
            abs64_slot_vaddr,
            init_array_slot_vaddr,
        }
    }

    fn build_minimal_arm32_elf() -> Vec<u8> {
        let mut buf = vec![0u8; 64];
        buf[0..4].copy_from_slice(ELFMAG);
        buf[EI_CLASS] = ELFCLASS32;
        buf[EI_DATA] = ELFDATA2LSB;
        buf[6] = 1;
        buf[16..18].copy_from_slice(&ET_DYN.to_le_bytes());
        buf[18..20].copy_from_slice(&EM_ARM.to_le_bytes());
        buf[20..24].copy_from_slice(&1u32.to_le_bytes());
        buf[40..42].copy_from_slice(&52u16.to_le_bytes()); // e_ehsize
        buf
    }

    fn build_minimal_x86_64_elf() -> Vec<u8> {
        let mut buf = vec![0u8; 64];
        buf[0..4].copy_from_slice(ELFMAG);
        buf[EI_CLASS] = ELFCLASS64;
        buf[EI_DATA] = ELFDATA2LSB;
        buf[6] = 1;
        buf[16..18].copy_from_slice(&ET_DYN.to_le_bytes());
        buf[18..20].copy_from_slice(&EM_X86_64.to_le_bytes());
        buf[20..24].copy_from_slice(&1u32.to_le_bytes());
        buf[52..54].copy_from_slice(&64u16.to_le_bytes());
        buf
    }

    #[test]
    fn loads_minimal_arm64_et_dyn_applies_relocations_and_exports_symbols() {
        // AArch64: `add x0, x0, #1; ret`
        let code = [0x9100_0400u32, 0xd65f_03c0u32];
        let elf = build_minimal_arm64_et_dyn(&code, true);

        let mut resolver = MapSymbolResolver::new();
        let fake_hook_addr: usize = 0x0000_1234_5678_9abc;
        let fake_plt_addr: usize = 0x0000_cafe_babe_0040;
        resolver.insert_in_library("libc.so", "external_hook", fake_hook_addr);
        resolver.insert_in_library("libc.so", "external_plt_fn", fake_plt_addr);

        let mut loader = Arm64ElfLoader::with_resolver(Arc::new(resolver));
        let base = loader
            .load_library("libsample.so", &elf.bytes)
            .expect("ARM64 ET_DYN should load cleanly");
        assert_ne!(base, 0);
        assert_eq!(loader.loaded_libraries(), vec!["libsample.so".to_string()]);

        // Resolve exported symbol address and verify it matches base + export_vaddr.
        let sym_addr = loader
            .resolve_symbol(Some("libsample.so"), "zydra_add_one")
            .expect("exported symbol must resolve");
        assert_eq!(sym_addr as u64, base + elf.export_vaddr);
        assert_eq!(
            loader.resolve_symbol(None, "zydra_add_one"),
            Some(sym_addr)
        );

        let lib = loader.get_library("libsample.so").expect("library present");
        assert_eq!(lib.dynamic().needed, vec!["libc.so".to_string()]);
        assert_eq!(lib.dynamic().soname.as_deref(), Some("libsample.so"));
        assert_eq!(lib.relocations_applied(), 5);
        assert!(!lib.x18_scan().uses_x18());

        // Verify R_AARCH64_RELATIVE relocated GOT[0] -> load_bias + relative_target_vaddr.
        let rel_val = lib
            .read_u64_at_vaddr(elf.relative_slot_vaddr)
            .expect("read relative slot");
        assert_eq!(rel_val, lib.load_bias() + elf.relative_target_vaddr);

        // Verify R_AARCH64_GLOB_DAT -> external_hook.
        let glob_val = lib
            .read_u64_at_vaddr(elf.glob_dat_slot_vaddr)
            .expect("read glob_dat slot");
        assert_eq!(glob_val, fake_hook_addr as u64);

        // Verify R_AARCH64_ABS64 -> external_hook + 0x10.
        let abs_val = lib
            .read_u64_at_vaddr(elf.abs64_slot_vaddr)
            .expect("read abs64 slot");
        assert_eq!(abs_val, (fake_hook_addr as u64) + 0x10);

        // Verify R_AARCH64_JUMP_SLOT -> external_plt_fn.
        let plt_val = lib
            .read_u64_at_vaddr(elf.jump_slot_vaddr)
            .expect("read jump_slot");
        assert_eq!(plt_val, fake_plt_addr as u64);

        // Verify DT_INIT_ARRAY picked up the relocated init pointer.
        assert_eq!(
            lib.dynamic().init_array,
            vec![lib.load_bias() + elf.export_vaddr]
        );
        assert_eq!(
            lib.read_u64_at_vaddr(elf.init_array_slot_vaddr).unwrap(),
            lib.load_bias() + elf.export_vaddr
        );

        // Unload cleanly triggers MappedRegion::drop -> munmap.
        assert!(loader.unload_library("libsample.so"));
        assert!(loader.loaded_libraries().is_empty());
    }

    #[test]
    fn rejects_arm32_and_x86_64_binaries_with_format_error() {
        let mut loader = Arm64ElfLoader::new();

        let err_arm32 = loader
            .load_library("libarm32.so", &build_minimal_arm32_elf())
            .expect_err("ARM32 ELF must be rejected");
        assert!(
            matches!(err_arm32, ZydraError::Format(_)),
            "expected ZydraError::Format, got {err_arm32:?}"
        );

        let err_x86 = loader
            .load_library("libx86_64.so", &build_minimal_x86_64_elf())
            .expect_err("x86_64 ELF must be rejected");
        assert!(
            matches!(err_x86, ZydraError::Format(_)),
            "expected ZydraError::Format, got {err_x86:?}"
        );
    }

    #[test]
    fn detects_x18_instructions_and_macos_version_threshold() {
        assert_eq!(parse_macos_version("26.4"), Some((26, 4, 0)));
        assert_eq!(parse_macos_version("26.5.1"), Some((26, 5, 1)));
        assert!(!is_macos_x18_capable(15, 5));
        assert!(!is_macos_x18_capable(26, 3));
        assert!(is_macos_x18_capable(26, 4));
        assert!(is_macos_x18_capable(26, 5));

        let plist = r#"<?xml version="1.0"?><dict><key>com.apple.developer.x18-abi</key><true/></dict>"#;
        assert_eq!(
            parse_x18_entitlement_plist(plist),
            vec!["com.apple.developer.x18-abi".to_string()]
        );

        // Live host probe runs without error.
        let support = detect_x18_abi_support();
        assert!(!support.host_arch.is_empty());

        // Static scanner catches Android ShadowCallStack x18 prologue/epilogue and ignores NOP/RET.
        let code = [
            0xd503_201fu32,      // nop
            INSN_SCS_PUSH_X30_X18, // str x30, [x18], #8
            0x9100_0400u32,      // add x0, x0, #1
            INSN_SCS_POP_X30_X18,  // ldr x30, [x18, #-8]!
            0xd65f_03c0u32,      // ret
        ];
        let elf = build_minimal_arm64_et_dyn(&code, false);
        let mut loader = Arm64ElfLoader::new();
        loader
            .load_library("libscs.so", &elf.bytes)
            .expect("SCS library loads");
        let lib = loader.get_library("libscs.so").unwrap();
        assert!(lib.x18_scan().uses_x18());
        assert!(lib.x18_scan().has_shadow_call_stack);
        assert_eq!(lib.x18_scan().hits.len(), 2);
    }

    #[test]
    fn resolves_imports_from_already_loaded_library_and_rejects_unresolved() {
        let code = [0x9100_0400u32, 0xd65f_03c0u32];
        let elf_with_imports = build_minimal_arm64_et_dyn(&code, true);

        // Without resolver, non-weak undefined symbols must fail cleanly with ZydraError::Runtime.
        let mut strict_loader = Arm64ElfLoader::new();
        let err = strict_loader
            .load_library("libneeds_hook.so", &elf_with_imports.bytes)
            .expect_err("unresolved symbol must fail");
        assert!(matches!(err, ZydraError::Runtime(_)));

        // When a first library exports `zydra_add_one`, a second lookup via `resolve_symbol(None, ...)`
        // finds it globally across loaded libraries.
        let elf_no_imports = build_minimal_arm64_et_dyn(&code, false);
        let base_a = strict_loader
            .load_library("libalpha.so", &elf_no_imports.bytes)
            .expect("libalpha loads");
        assert_eq!(
            strict_loader.resolve_symbol(None, "zydra_add_one"),
            Some((base_a + elf_no_imports.export_vaddr) as usize)
        );
        let summary = summarize_loaded_libraries(&strict_loader);
        assert_eq!(summary.get("libalpha.so"), Some(&1));
    }
}

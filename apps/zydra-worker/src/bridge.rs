//! Cross-lane adapters connecting Bionic libc, ARM64 ELF loading, pure-Rust native shims,
//! DEX verification, JDWP safepoints, and VM framework bridges.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tracing::trace;
use zydra_abi::{DexEngine, DexValue, VirtualFs};
use zydra_bionic::{BionicRuntime, LogRingBuffer};
use zydra_dex::{verify_method, DexFile};
use zydra_elf::SymbolResolver;
use zydra_interp::RustDexVm;
use zydra_jdwp::protocol::type_tag;
use zydra_jdwp::state::{DebugLocation, DebugSessionState, DebugStackFrame};
use zydra_shims::{AudioShim, CompressionFormat, CryptoShim, SqlValue, SqliteShim, ZlibShim};
use zydra_types::{InstalledPackage, LogEntry, LogLevel, ZydraResult};

/// Adapts [`BionicRuntime`] to `zydra_elf::SymbolResolver` so `Arm64ElfLoader` resolves
/// Android NDK/Bionic imports (`libc.so`, `liblog.so`, `libm.so`, `libEGL.so`, etc.).
pub struct BionicSymbolResolver {
    bionic: Arc<BionicRuntime>,
}

impl BionicSymbolResolver {
    pub fn new(bionic: Arc<BionicRuntime>) -> Self {
        Self { bionic }
    }
}

impl SymbolResolver for BionicSymbolResolver {
    fn resolve_symbol(&self, soname: Option<&str>, symbol: &str) -> Option<usize> {
        self.bionic.resolve_symbol(soname, symbol)
    }
}

/// Bundled pure-Rust native Android shims (`SQLite`, `Zlib`, `Crypto`, `Audio`) for a worker.
pub struct NativeShims {
    pub sqlite: SqliteShim,
    pub audio: AudioShim,
    _crypto: CryptoShim,
    _zlib: ZlibShim,
}

impl NativeShims {
    /// Initialize jailed SQLite metadata DB and headless-safe Audio/Crypto/Zlib shims.
    pub fn open(vfs: &Arc<dyn VirtualFs>) -> ZydraResult<Self> {
        let sqlite = SqliteShim::open_jailed(vfs, "/data/system/packages.db")?;
        sqlite.exec(
            "CREATE TABLE IF NOT EXISTS installed_packages (
                package_name TEXT PRIMARY KEY,
                label TEXT NOT NULL,
                version_name TEXT NOT NULL,
                version_code INTEGER NOT NULL,
                sha256 TEXT NOT NULL,
                dex_crc32 INTEGER NOT NULL,
                size_bytes INTEGER NOT NULL,
                installed_at TEXT NOT NULL
            );",
        )?;

        Ok(Self {
            sqlite,
            audio: AudioShim::new(),
            _crypto: CryptoShim,
            _zlib: ZlibShim,
        })
    }

    /// Record or update an installed package entry in the jailed SQLite catalog.
    pub fn record_installed_package(
        &self,
        pkg: &InstalledPackage,
        bundle_sha256: &str,
        dex_crc32: u32,
    ) -> ZydraResult<()> {
        self.sqlite.execute(
            "INSERT OR REPLACE INTO installed_packages
                (package_name, label, version_name, version_code, sha256, dex_crc32, size_bytes, installed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8);",
            &[
                SqlValue::Text(pkg.package_name.clone()),
                SqlValue::Text(pkg.label.clone()),
                SqlValue::Text(pkg.version_name.clone()),
                SqlValue::Integer(pkg.version_code),
                SqlValue::Text(bundle_sha256.to_string()),
                SqlValue::Integer(i64::from(dex_crc32)),
                SqlValue::Integer(pkg.size_bytes as i64),
                SqlValue::Text(pkg.installed_at.to_rfc3339()),
            ],
        )?;
        Ok(())
    }

    /// Return the count of packages cataloged in the jailed SQLite database.
    pub fn installed_package_count(&self) -> ZydraResult<i64> {
        let res = self
            .sqlite
            .query_rows("SELECT COUNT(*) FROM installed_packages;", &[])?;
        Ok(res
            .rows
            .first()
            .and_then(|row| row.first())
            .and_then(SqlValue::as_i64)
            .unwrap_or(0))
    }

    pub fn sha256_hex(&self, data: &[u8]) -> String {
        let _ = &self._crypto;
        CryptoShim::sha256_hex(data)
    }

    pub fn crc32(&self, data: &[u8]) -> u32 {
        let _ = &self._zlib;
        ZlibShim::crc32(data)
    }

    pub fn zlib_compress(&self, data: &[u8]) -> ZydraResult<Vec<u8>> {
        let _ = &self._zlib;
        ZlibShim::compress(CompressionFormat::Zlib, data, 6)
    }

    pub fn zlib_decompress(&self, data: &[u8]) -> ZydraResult<Vec<u8>> {
        let _ = &self._zlib;
        ZlibShim::decompress(CompressionFormat::Zlib, data)
    }
}

/// Summary produced by validating a raw DEX binary with `zydra-dex`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedDexSummary {
    pub version: u32,
    pub class_count: usize,
    pub method_count: usize,
    pub sha256: String,
    pub crc32: u32,
}

/// Parse a DEX binary with `zydra-dex` (validating header & Adler-32 checksum) and verify
/// every Dalvik method's registers, branch targets, and constant pool references.
pub fn verify_dex_bytes(bytes: &[u8]) -> ZydraResult<VerifiedDexSummary> {
    let dex = DexFile::parse(bytes)?;
    let mut method_count = 0usize;

    for cls in &dex.class_defs {
        if let Some(class_data) = &cls.class_data {
            for method in class_data
                .direct_methods
                .iter()
                .chain(class_data.virtual_methods.iter())
            {
                if let Some(code) = &method.code {
                    verify_method(&dex, code)?;
                    method_count += 1;
                }
            }
        }
    }

    Ok(VerifiedDexSummary {
        version: dex.header.version,
        class_count: dex.class_defs.len(),
        method_count,
        sha256: CryptoShim::sha256_hex(bytes),
        crc32: ZlibShim::crc32(bytes),
    })
}

/// Return current Unix epoch timestamp in milliseconds.
pub fn now_timestamp_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Wire Android framework native bridges, GMS stubs, crypto/zlib shims, and JDWP safepoint
/// tracking onto a [`RustDexVm`] instance.
pub fn register_vm_bridges(
    vm: &mut RustDexVm,
    bionic: Arc<BionicRuntime>,
    logs: Arc<LogRingBuffer>,
    debug_state: Arc<DebugSessionState>,
    gms_status: i32,
    gms_version: i32,
) {
    let pid = std::process::id();

    // android.util.Log.{v,d,i,w,e}(String tag, String msg) -> int
    for (method, level) in [
        ("v", LogLevel::Verbose),
        ("d", LogLevel::Debug),
        ("i", LogLevel::Info),
        ("w", LogLevel::Warn),
        ("e", LogLevel::Error),
    ] {
        let log_sink = Arc::clone(&logs);
        vm.register_native(
            "Landroid/util/Log;",
            method,
            "(Ljava/lang/String;Ljava/lang/String;)I",
            Box::new(move |args| {
                let tag = args
                    .first()
                    .and_then(DexValue::as_str)
                    .unwrap_or("Android")
                    .to_string();
                let message = args
                    .get(1)
                    .and_then(DexValue::as_str)
                    .unwrap_or("")
                    .to_string();
                let len = message.len() as i32;
                log_sink.push(LogEntry {
                    timestamp_ms: now_timestamp_ms(),
                    level,
                    tag,
                    pid,
                    tid: pid,
                    message,
                });
                Ok(DexValue::Int(len))
            }),
        );
    }

    // android.os.SystemProperties.get(String key) -> String
    let bionic_props = Arc::clone(&bionic);
    vm.register_native(
        "Landroid/os/SystemProperties;",
        "get",
        "(Ljava/lang/String;)Ljava/lang/String;",
        Box::new(move |args| {
            let key = args.first().and_then(DexValue::as_str).unwrap_or("");
            let value = bionic_props.get_system_property(key).unwrap_or_default();
            Ok(DexValue::String(value))
        }),
    );

    // com.google.android.gms.common.GoogleApiAvailability
    vm.register_native(
        "Lcom/google/android/gms/common/GoogleApiAvailability;",
        "isGooglePlayServicesAvailable",
        "()I",
        Box::new(move |_| Ok(DexValue::Int(gms_status))),
    );
    vm.register_native(
        "Lcom/google/android/gms/common/GoogleApiAvailability;",
        "getApkVersion",
        "()I",
        Box::new(move |_| Ok(DexValue::Int(gms_version))),
    );

    // Pure-Rust Crypto & Zlib native bridge methods
    vm.register_native(
        "Lzydra/shims/Crypto;",
        "sha256Hex",
        "(Ljava/lang/String;)Ljava/lang/String;",
        Box::new(|args| {
            let input = args.first().and_then(DexValue::as_str).unwrap_or("");
            Ok(DexValue::String(CryptoShim::sha256_hex(input.as_bytes())))
        }),
    );
    vm.register_native(
        "Lzydra/shims/Zlib;",
        "crc32",
        "(Ljava/lang/String;)I",
        Box::new(|args| {
            let input = args.first().and_then(DexValue::as_str).unwrap_or("");
            Ok(DexValue::Int(ZlibShim::crc32(input.as_bytes()) as i32))
        }),
    );

    // Wire JDWP safepoint inspection callback to `DebugSessionState`.
    vm.set_safepoint_callback(Box::new(move |ctx| {
        if ctx.pc == 0 || debug_state.is_suspended() {
            if let Some(req_id) = debug_state.matches_method_entry(ctx.class_descriptor) {
                trace!(
                    req_id,
                    class = ctx.class_descriptor,
                    method = ctx.method_name,
                    pc = ctx.pc,
                    "JDWP method entry safepoint matched"
                );
            }

            if debug_state.is_suspended() {
                let class_id = debug_state
                    .classes_by_signature(ctx.class_descriptor)
                    .first()
                    .map(|c| c.type_id)
                    .unwrap_or_else(|| debug_state.register_class(ctx.class_descriptor));
                let mut locals = BTreeMap::new();
                for (slot, val) in ctx.registers.iter().enumerate() {
                    locals.insert(slot as i32, val.clone());
                }
                debug_state.update_thread_frames(
                    1,
                    vec![DebugStackFrame {
                        frame_id: 1,
                        location: DebugLocation {
                            type_tag: type_tag::CLASS,
                            class_id,
                            method_id: 1,
                            index: ctx.pc as u64,
                        },
                        locals,
                    }],
                );
            }
        }
        Ok(())
    }));
}

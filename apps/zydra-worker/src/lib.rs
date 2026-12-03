//! Sandboxed per-instance Android 14 runtime worker integrating Lanes A–F.

pub mod bridge;
pub mod cli;
pub mod inflater;
pub mod jvm_host;
pub mod runtime;
pub mod ui;

pub use cli::{apply_process_sandbox, load_profile_with_overrides, WorkerArgs};
pub use inflater::{decode_bitmap_bytes, CachedApkVisuals, DetectedAppFramework};
pub use jvm_host::{ensure_translated_jar, JvmAppSession, JvmHostEnvironment, JvmLaunchSpec};
pub use runtime::{run_ndjson_loop, WorkerRuntime, WorkerRuntimeConfig, AUTO_SSL_BYPASS_HOOK_ID};

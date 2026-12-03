//! Bidirectional macOS Clipboard bridge (`pbcopy` / `pbpaste`) with an isolated
//! in-memory backend for deterministic, side-effect-free unit testing.

use parking_lot::Mutex;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::Arc;
use zydra_types::{ZydraError, ZydraResult};

/// Abstract host clipboard backend.
pub trait ClipboardBackend: Send + Sync {
    fn get_text(&self) -> ZydraResult<String>;
    fn set_text(&self, text: &str) -> ZydraResult<()>;
}

/// Isolated in-memory clipboard backend for tests and headless CI environments.
#[derive(Debug, Default)]
pub struct InMemoryClipboard {
    content: Mutex<String>,
}

impl InMemoryClipboard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_initial(initial: impl Into<String>) -> Self {
        Self {
            content: Mutex::new(initial.into()),
        }
    }
}

impl ClipboardBackend for InMemoryClipboard {
    fn get_text(&self) -> ZydraResult<String> {
        Ok(self.content.lock().clone())
    }

    fn set_text(&self, text: &str) -> ZydraResult<()> {
        *self.content.lock() = text.to_string();
        Ok(())
    }
}

/// Native macOS clipboard backend using `/usr/bin/pbpaste` and `/usr/bin/pbcopy` with UTF-8 locale.
#[derive(Debug, Default, Clone, Copy)]
pub struct MacOsClipboard;

impl MacOsClipboard {
    pub fn new() -> Self {
        Self
    }
}

impl ClipboardBackend for MacOsClipboard {
    fn get_text(&self) -> ZydraResult<String> {
        let output = Command::new("/usr/bin/pbpaste")
            .env("LANG", "en_US.UTF-8")
            .output()
            .map_err(|e| ZydraError::Runtime(format!("failed to execute pbpaste: {e}")))?;
        if !output.status.success() {
            return Err(ZydraError::Runtime(format!(
                "pbpaste exited with status {}",
                output.status
            )));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    fn set_text(&self, text: &str) -> ZydraResult<()> {
        let mut child = Command::new("/usr/bin/pbcopy")
            .env("LANG", "en_US.UTF-8")
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| ZydraError::Runtime(format!("failed to spawn pbcopy: {e}")))?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(text.as_bytes())?;
        }
        let status = child
            .wait()
            .map_err(|e| ZydraError::Runtime(format!("failed waiting on pbcopy: {e}")))?;
        if !status.success() {
            return Err(ZydraError::Runtime(format!(
                "pbcopy exited with status {status}"
            )));
        }
        Ok(())
    }
}

/// Bidirectional host <-> Android clipboard synchronizer with echo suppression.
pub struct ClipboardSyncBridge {
    host: Arc<dyn ClipboardBackend>,
    state: Mutex<SyncState>,
}

#[derive(Debug, Default)]
struct SyncState {
    android_text: String,
    last_synced_host_text: Option<String>,
    sync_generation: u64,
}

impl std::fmt::Debug for ClipboardSyncBridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = self.state.lock();
        f.debug_struct("ClipboardSyncBridge")
            .field("android_len", &s.android_text.len())
            .field("sync_generation", &s.sync_generation)
            .finish()
    }
}

impl ClipboardSyncBridge {
    pub fn new(host: Arc<dyn ClipboardBackend>) -> Self {
        Self {
            host,
            state: Mutex::new(SyncState::default()),
        }
    }

    /// Read directly from the host clipboard backend.
    pub fn host_get(&self) -> ZydraResult<String> {
        self.host.get_text()
    }

    /// Write directly to the host clipboard backend and record sync state.
    pub fn host_set(&self, text: &str) -> ZydraResult<()> {
        self.host.set_text(text)?;
        let mut s = self.state.lock();
        s.android_text = text.to_string();
        s.last_synced_host_text = Some(text.to_string());
        s.sync_generation += 1;
        Ok(())
    }

    /// Pull changes from macOS host clipboard into Android's virtual clipboard.
    /// Returns `Some(new_text)` only if the host clipboard changed since the last sync.
    pub fn pull_host_to_android(&self) -> ZydraResult<Option<String>> {
        let host_text = self.host.get_text()?;
        let mut s = self.state.lock();
        if s.last_synced_host_text.as_deref() == Some(host_text.as_str()) {
            return Ok(None);
        }
        s.android_text = host_text.clone();
        s.last_synced_host_text = Some(host_text.clone());
        s.sync_generation += 1;
        Ok(Some(host_text))
    }

    /// Push a copy event originating inside the Android instance out to the host clipboard.
    pub fn push_android_to_host(&self, android_text: &str) -> ZydraResult<()> {
        self.host.set_text(android_text)?;
        let mut s = self.state.lock();
        s.android_text = android_text.to_string();
        s.last_synced_host_text = Some(android_text.to_string());
        s.sync_generation += 1;
        Ok(())
    }

    /// Read the current virtual Android clipboard text.
    pub fn android_text(&self) -> String {
        self.state.lock().android_text.clone()
    }

    pub fn sync_generation(&self) -> u64 {
        self.state.lock().sync_generation
    }
}

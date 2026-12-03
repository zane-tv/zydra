//! Wave-2 `MediaHooks` backed by `zydra-media::ZydraMediaController`.

use std::path::{Path, PathBuf};
use zydra_abi::MediaController;
use zydra_daemon::MediaHooks;
use zydra_media::ZydraMediaController;
use zydra_types::ZydraResult;

/// Production `MediaHooks` implementation delegating screen recording and host clipboard sync
/// to [`ZydraMediaController`].
pub struct RealMediaHooks {
    controller: ZydraMediaController,
}

impl Default for RealMediaHooks {
    fn default() -> Self {
        Self::new()
    }
}

impl RealMediaHooks {
    /// Production media hooks connected to macOS host clipboard + pure-Rust MP4 recorder.
    pub fn new() -> Self {
        Self {
            controller: ZydraMediaController::new(),
        }
    }

    /// Isolated media hooks using an in-memory clipboard (never modifies host clipboard).
    #[cfg(test)]
    pub fn new_for_testing() -> Self {
        Self {
            controller: ZydraMediaController::new_for_testing(),
        }
    }
}

impl MediaHooks for RealMediaHooks {
    fn start_recording(&self, instance: &str, output_path: &Path) -> ZydraResult<()> {
        self.controller.start_recording(instance, output_path)
    }

    fn stop_recording(&self, instance: &str) -> ZydraResult<PathBuf> {
        self.controller.stop_recording(instance)
    }

    fn clipboard_get(&self) -> ZydraResult<String> {
        self.controller.clipboard_get()
    }

    fn clipboard_set(&self, text: &str) -> ZydraResult<()> {
        self.controller.clipboard_set(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn real_media_hooks_recording_and_clipboard_roundtrip() {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "zydrad-media-test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mp4 = dir.join("rec.mp4");

        let hooks = RealMediaHooks::new_for_testing();
        hooks.clipboard_set("hello-zydrad").unwrap();
        assert_eq!(hooks.clipboard_get().unwrap(), "hello-zydrad");

        hooks.start_recording("zyd-media-1", &mp4).unwrap();
        let saved = hooks.stop_recording("zyd-media-1").unwrap();
        assert_eq!(saved, mp4);
        assert!(saved.is_file());

        let _ = std::fs::remove_dir_all(&dir);
    }
}

//! `Zydra.app` — Native macOS GPUI Desktop Application for Zydra Android 14 Runtime.
//!
//! Launches with zero configuration:
//! - Reuses an already-running external `zydrad` over `~/.zydra/daemon.sock` if present
//! - Otherwise automatically starts an embedded `ZydraDaemon` with real APFS CoW storage
//!   (`zydra-vfs`), real APK/Split APK inspection (`zydra-apk`), real host RAM detection
//!   (`zydra-sandbox`), Unix JSON-RPC server, Axum REST/WS/MCP (`127.0.0.1:7777`), and
//!   ADB host server (`127.0.0.1:5037`) when ports are free.

mod backend;
mod bridge;
mod command_palette;
mod create_modal;
mod player_window;
mod settings_modal;
mod shell;
mod toast;

#[cfg(test)]
mod tests;

use crate::backend::BootstrapConfig;
use crate::bridge::{ControllerBridge, DEFAULT_TELEMETRY_POLL_INTERVAL};
use crate::shell::ZydraShellView;
use gpui::{
    App, AppContext, Application, TitlebarOptions, WindowBackgroundAppearance, WindowBounds,
    WindowOptions, point, px, size,
};
use std::sync::Arc;
use tracing::{error, info};
use zydra_theme::UiPreferences;

/// Main window geometry calibrated for an edge-to-edge 3-pane native macOS desktop app.
pub const MAIN_WINDOW_WIDTH_PX: f32 = 1440.0;
pub const MAIN_WINDOW_HEIGHT_PX: f32 = 920.0;
pub const MAIN_WINDOW_MIN_WIDTH_PX: f32 = 1080.0;
pub const MAIN_WINDOW_MIN_HEIGHT_PX: f32 = 700.0;

/// Top-level GPUI application launcher for `Zydra.app`.
pub struct ZydraDesktopApp;

impl ZydraDesktopApp {
    /// Boot the zero-config backend bridge and run the GPUI macOS event loop.
    pub fn run() -> anyhow::Result<()> {
        let bridge = ControllerBridge::start(
            BootstrapConfig::default(),
            Some(DEFAULT_TELEMETRY_POLL_INTERVAL),
        )?;
        info!(mode = ?bridge.backend_mode(), "Launching Zydra Desktop GPUI application");

        let bridge_for_shutdown = Arc::clone(&bridge);
        Application::new().run(move |cx: &mut App| {
            gpui_component::init(cx);
            let prefs = UiPreferences::load_default();
            let initial_mode = prefs.theme.resolve(cx.window_appearance());
            zydra_theme::apply_zydra_theme_mode(cx, initial_mode);

            cx.on_window_closed({
                let bridge_close = Arc::clone(&bridge_for_shutdown);
                move |cx| {
                    if cx.windows().is_empty() {
                        bridge_close.shutdown();
                        cx.quit();
                    }
                }
            })
            .detach();

            let bounds = WindowBounds::centered(
                size(px(MAIN_WINDOW_WIDTH_PX), px(MAIN_WINDOW_HEIGHT_PX)),
                cx,
            );
            // Custom transparent macOS titlebar so Zydra paints its own 42px unified App Bar
            // seamlessly around the native macOS traffic-light buttons.
            let options = WindowOptions {
                window_bounds: Some(bounds),
                window_min_size: Some(size(
                    px(MAIN_WINDOW_MIN_WIDTH_PX),
                    px(MAIN_WINDOW_MIN_HEIGHT_PX),
                )),
                titlebar: Some(TitlebarOptions {
                    title: None,
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(14.0), px(14.0))),
                }),
                window_background: WindowBackgroundAppearance::Opaque,
                focus: true,
                show: true,
                ..Default::default()
            };

            if let Err(err) = cx.open_window(options, |window, cx| {
                let shell = cx.new(|cx| ZydraShellView::new(Arc::clone(&bridge), prefs, window, cx));
                cx.new(|cx| gpui_component::Root::new(shell, window, cx))
            }) {
                error!(error = %err, "Failed to open main Zydra macOS window");
                cx.quit();
                return;
            }

            cx.activate(true);
        });

        Ok(())
    }
}

fn main() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,zydra_desktop=debug"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();

    if let Err(err) = ZydraDesktopApp::run() {
        error!(error = %err, "Zydra Desktop exited with error");
        std::process::exit(1);
    }
}

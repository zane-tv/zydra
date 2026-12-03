//! Full `clap` command-line interface definitions for `zydra`.

use clap::{Args, Parser, Subcommand, ValueEnum};
use std::path::PathBuf;
use zydra_types::{HookKind, ProxyKind, ZydraError, ZydraResult};

/// Zydra — Clean-room native Android 14 runtime & multi-instance fleet CLI for Apple Silicon.
#[derive(Debug, Parser)]
#[command(name = "zydra", version, about, propagate_version = true)]
pub struct Cli {
    /// Path to the `zydrad` Unix domain socket (defaults to `~/.zydra/daemon.sock` or `$ZYDRA_HOME/daemon.sock`).
    #[arg(long, global = true)]
    pub socket: Option<PathBuf>,

    /// Emit machine-readable JSON output.
    #[arg(long, global = true)]
    pub json: bool,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Show `zydrad` daemon status, bound ports, instance count, and RAM budget.
    Status,

    /// Show global host RAM budget and running instance allocation.
    RamBudget,

    /// Start or stop the `zydrad` background supervisor daemon.
    Daemon {
        #[command(subcommand)]
        action: DaemonAction,
    },

    /// Manage virtual Android 14 device instances.
    Instance {
        #[command(subcommand)]
        action: InstanceAction,
    },

    /// Install, uninstall, list, and launch Android APK/XAPK/APKS/APKM packages.
    Package {
        #[command(subcommand)]
        action: PackageAction,
    },

    /// Send touch, swipe, text, key, navigation, and rotation input events.
    Input {
        #[command(subcommand)]
        action: InputAction,
    },

    /// Capture screenshots and inspect display surfaces.
    Screen {
        #[command(subcommand)]
        action: ScreenAction,
    },

    /// Inspect Android accessibility / UI view hierarchies.
    Ui {
        #[command(subcommand)]
        action: UiAction,
    },

    /// Manage instant APFS Copy-on-Write rootfs snapshots.
    Snapshot {
        #[command(subcommand)]
        action: SnapshotAction,
    },

    /// Acquire, release, and list ephemeral AI agent pool leases.
    Lease {
        #[command(subcommand)]
        action: LeaseAction,
    },

    /// Configure virtual GPS, hardware sensors, network proxy/MITM, and device identity.
    Device {
        #[command(subcommand)]
        action: DeviceAction,
    },

    /// Inspect logcat, HTTP traffic, DEX method hooks, and privileged mode.
    Debug {
        #[command(subcommand)]
        action: DebugAction,
    },

    /// Run a Model Context Protocol (MCP) server over stdin/stdout connected to `zydrad`.
    Mcp,
}

#[derive(Debug, Subcommand)]
pub enum DaemonAction {
    /// Start `zydrad` as a detached background process.
    Start(DaemonStartArgs),
    /// Request graceful shutdown of the running `zydrad` daemon.
    Stop,
}

#[derive(Debug, Args)]
pub struct DaemonStartArgs {
    /// Custom Zydra home directory (`~/.zydra` by default).
    #[arg(long)]
    pub home: Option<PathBuf>,

    /// Explicit path to the `zydrad` binary (auto-discovered beside `zydra` or on `PATH`).
    #[arg(long)]
    pub daemon_bin: Option<PathBuf>,

    /// REST/WS/MCP HTTP bind address (default `127.0.0.1:7777`).
    #[arg(long)]
    pub api_bind: Option<String>,

    /// Optional Bearer authentication token for HTTP/WS/MCP endpoints.
    #[arg(long)]
    pub api_token: Option<String>,

    /// Standalone ADB host server port (default `5037`).
    #[arg(long)]
    pub adb_port: Option<u16>,

    /// Disable standalone ADB host server (`:5037`).
    #[arg(long)]
    pub no_adb: bool,

    /// Explicit path to `zydra-worker` binary passed through to `zydrad`.
    #[arg(long)]
    pub worker_bin: Option<PathBuf>,

    /// Run workers in-process inside `zydrad` instead of spawning child processes.
    #[arg(long)]
    pub in_process: bool,

    /// Enable macOS Seatbelt SBPL sandboxing for spawned `zydra-worker` processes.
    #[arg(long)]
    pub sandbox: bool,
}

#[derive(Debug, Subcommand)]
pub enum InstanceAction {
    /// Create a new isolated virtual Android 14 device instance.
    Create {
        /// Unique case-insensitive instance name.
        name: String,

        /// Hardware preset (`pixel-8`, `pixel-8-pro`, `samsung-galaxy-s24`, `oneplus-12`, `xiaomi-14`, `generic-tablet`).
        #[arg(long)]
        preset: Option<String>,

        /// Maximum per-instance RAM allocation in MB (default 384).
        #[arg(long)]
        max_ram_mb: Option<u32>,

        /// Maximum DEX VM GC heap in MB (default 192).
        #[arg(long)]
        gc_heap_mb: Option<u32>,
    },

    /// List all configured instances.
    List,

    /// Inspect detailed profile metadata for a single instance.
    Get {
        /// Instance ID, name, or serial.
        id: String,
    },

    /// Start an instance (mini-launcher, direct APK launch, or headless mode).
    Start {
        /// Instance ID or name.
        id: String,

        /// Target Android package name to launch directly.
        #[arg(long)]
        package: Option<String>,

        /// Optional fully-qualified Activity name (used with `--package`).
        #[arg(long)]
        activity: Option<String>,

        /// Boot in headless mode (lazy GPU rendering on screencap/stream).
        #[arg(long)]
        headless: bool,

        /// Bypass the global host RAM budget guard.
        #[arg(long)]
        force: bool,
    },

    /// Stop a running instance.
    Stop {
        /// Instance ID or name.
        id: String,
    },

    /// Clone an existing instance using instant APFS Copy-on-Write (`clonefile`).
    Clone {
        /// Source instance ID or name.
        src: String,

        /// Unique name for the cloned instance.
        new_name: String,
    },

    /// Permanently delete an instance and its rootfs.
    Delete {
        /// Instance ID or name.
        id: String,
    },

    /// Show live runtime telemetry (RSS, GC heap, CPU, boot ms, FPS, PID).
    Metrics {
        /// Instance ID or name.
        id: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum PackageAction {
    /// Install an `.apk`, `.apks`, `.xapk`, or `.apkm` onto an instance.
    Install {
        /// Instance ID or name.
        instance: String,

        /// Path to the APK or split APK bundle on the host.
        apk_path: PathBuf,

        /// Automatically grant declared runtime permissions on install.
        #[arg(long)]
        grant_permissions: bool,
    },

    /// Uninstall an installed Android package from an instance.
    Uninstall {
        /// Instance ID or name.
        instance: String,

        /// Android package name (e.g. `com.example.app`).
        pkg: String,
    },

    /// List packages installed on an instance.
    List {
        /// Instance ID or name.
        instance: String,
    },

    /// Launch an installed package inside a running instance.
    Launch {
        /// Instance ID or name.
        instance: String,

        /// Android package name.
        pkg: String,

        /// Optional fully-qualified Activity class name.
        #[arg(long)]
        activity: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum InputAction {
    /// Tap the screen at pixel coordinates `(x, y)`.
    Tap {
        instance: String,
        #[arg(allow_hyphen_values = true)]
        x: f32,
        #[arg(allow_hyphen_values = true)]
        y: f32,
    },

    /// Swipe from `(x1, y1)` to `(x2, y2)`.
    Swipe {
        instance: String,
        #[arg(allow_hyphen_values = true)]
        x1: f32,
        #[arg(allow_hyphen_values = true)]
        y1: f32,
        #[arg(allow_hyphen_values = true)]
        x2: f32,
        #[arg(allow_hyphen_values = true)]
        y2: f32,
        /// Swipe gesture duration in milliseconds.
        #[arg(long, default_value_t = 300)]
        duration_ms: u32,
    },

    /// Type UTF-8 text into the currently focused field.
    Text {
        instance: String,
        text: String,
    },

    /// Send an Android KeyEvent keycode (press + release by default).
    Key {
        instance: String,
        keycode: i32,
        /// Send only key-down event.
        #[arg(long, conflicts_with = "up")]
        down: bool,
        /// Send only key-up event.
        #[arg(long, conflicts_with = "down")]
        up: bool,
    },

    /// Send Android Back navigation event.
    Back { instance: String },

    /// Send Android Home navigation event.
    Home { instance: String },

    /// Send Android Recents navigation event.
    Recents { instance: String },

    /// Rotate device display orientation (0, 90, 180, or 270 degrees).
    Rotate {
        instance: String,
        degrees: u16,
    },
}

#[derive(Debug, Subcommand)]
pub enum ScreenAction {
    /// Capture a PNG screenshot of a running instance.
    Capture {
        instance: String,
        /// Output PNG file path (use `-` to write raw PNG bytes to stdout).
        #[arg(short = 'o', long = "output")]
        output: Option<PathBuf>,
    },

    /// Inspect zero-copy `IOSurface` / framebuffer surface descriptor.
    Surface { instance: String },
}

#[derive(Debug, Subcommand)]
pub enum UiAction {
    /// Dump the active UI / accessibility hierarchy tree.
    Dump {
        instance: String,
        /// Render in Android `uiautomator` XML format instead of structured text/JSON.
        #[arg(long)]
        xml: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum SnapshotAction {
    /// Create an instant APFS CoW rootfs snapshot.
    Create { instance: String, name: String },

    /// Restore an instance's rootfs from a snapshot.
    Restore {
        instance: String,
        snapshot_id: String,
    },

    /// List snapshots for an instance.
    List { instance: String },

    /// Delete a snapshot by ID or name.
    Delete {
        instance: String,
        snapshot_id: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum LeaseAction {
    /// Acquire an ephemeral leased instance for an AI agent or test runner.
    Acquire {
        /// Identifier of the agent or workflow leasing the instance.
        holder: String,

        /// Optional golden source instance to APFS-clone.
        #[arg(long)]
        source: Option<String>,

        /// Lease TTL in seconds (default 300).
        #[arg(long)]
        ttl: Option<u64>,

        /// Launch visibly instead of headless.
        #[arg(long)]
        visible: bool,
    },

    /// Release a lease and automatically clean up its ephemeral instance.
    Release { lease_id: String },

    /// List all active leases.
    List,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliProxyKind {
    None,
    Http,
    Https,
    Socks5,
}

impl From<CliProxyKind> for ProxyKind {
    fn from(value: CliProxyKind) -> Self {
        match value {
            CliProxyKind::None => ProxyKind::None,
            CliProxyKind::Http => ProxyKind::Http,
            CliProxyKind::Https => ProxyKind::Https,
            CliProxyKind::Socks5 => ProxyKind::Socks5,
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum DeviceAction {
    /// Set simulated GPS coordinates for an instance.
    Gps {
        instance: String,
        #[arg(allow_hyphen_values = true)]
        latitude: f64,
        #[arg(allow_hyphen_values = true)]
        longitude: f64,
        #[arg(long, default_value_t = 15.0, allow_hyphen_values = true)]
        altitude: f64,
        #[arg(long, default_value_t = 0.0)]
        speed: f32,
        #[arg(long, default_value_t = 0.0)]
        bearing: f32,
        #[arg(long, default_value_t = 5.0)]
        accuracy: f32,
    },

    /// Update simulated battery, accelerometer, gyroscope, and orientation sensors.
    Sensors {
        instance: String,
        /// Battery percentage (0–100).
        #[arg(long)]
        battery: Option<u8>,
        /// Whether the battery is charging.
        #[arg(long)]
        charging: Option<bool>,
        /// Battery temperature in Celsius.
        #[arg(long, allow_hyphen_values = true)]
        temp: Option<f32>,
        /// Accelerometer vector as `x,y,z` (m/s^2).
        #[arg(long, allow_hyphen_values = true)]
        accel: Option<String>,
        /// Gyroscope vector as `x,y,z` (rad/s).
        #[arg(long, allow_hyphen_values = true)]
        gyro: Option<String>,
        /// Device orientation in degrees (0, 90, 180, or 270).
        #[arg(long)]
        orientation: Option<u16>,
    },

    /// Configure per-instance upstream proxy, MITM TLS inspection, SSL bypass, and throttling.
    Network {
        instance: String,
        #[arg(long, value_enum)]
        proxy_kind: Option<CliProxyKind>,
        #[arg(long)]
        proxy_host: Option<String>,
        #[arg(long)]
        proxy_port: Option<u16>,
        #[arg(long)]
        proxy_user: Option<String>,
        #[arg(long)]
        proxy_pass: Option<String>,
        #[arg(long)]
        mitm: Option<bool>,
        #[arg(long)]
        ssl_pinning_bypass: Option<bool>,
        #[arg(long)]
        offline: Option<bool>,
        #[arg(long)]
        latency_ms: Option<u32>,
        #[arg(long)]
        bandwidth_kbps: Option<u32>,
    },

    /// Update virtual `android.os.Build` & display identity (from preset or custom fields).
    Identity {
        instance: String,
        /// Apply a hardware preset before any individual field overrides.
        #[arg(long)]
        preset: Option<String>,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        manufacturer: Option<String>,
        #[arg(long)]
        brand: Option<String>,
        #[arg(long)]
        device: Option<String>,
        #[arg(long)]
        serial: Option<String>,
        #[arg(long)]
        android_id: Option<String>,
        #[arg(long)]
        locale: Option<String>,
        #[arg(long)]
        timezone: Option<String>,
        #[arg(long)]
        width: Option<u32>,
        #[arg(long)]
        height: Option<u32>,
        #[arg(long)]
        dpi: Option<u32>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliHookKind {
    Trace,
    ReturnBool,
    ReturnInt,
    ReturnNull,
    ReturnString,
    SslPinningBypass,
}

impl CliHookKind {
    pub fn into_hook_kind(self, value: Option<String>) -> ZydraResult<HookKind> {
        match self {
            Self::Trace => Ok(HookKind::Trace),
            Self::ReturnNull => Ok(HookKind::ReturnNull),
            Self::SslPinningBypass => Ok(HookKind::SslPinningBypass),
            Self::ReturnBool => {
                let raw = value.ok_or_else(|| {
                    ZydraError::Usage("--value <true|false> is required for return-bool".into())
                })?;
                let parsed: bool = raw.parse().map_err(|_| {
                    ZydraError::Usage(format!("invalid boolean value '{}' for return-bool", raw))
                })?;
                Ok(HookKind::ReturnBool { value: parsed })
            }
            Self::ReturnInt => {
                let raw = value.ok_or_else(|| {
                    ZydraError::Usage("--value <i32> is required for return-int".into())
                })?;
                let parsed: i32 = raw.parse().map_err(|_| {
                    ZydraError::Usage(format!("invalid integer value '{}' for return-int", raw))
                })?;
                Ok(HookKind::ReturnInt { value: parsed })
            }
            Self::ReturnString => {
                let raw = value.ok_or_else(|| {
                    ZydraError::Usage("--value <str> is required for return-string".into())
                })?;
                Ok(HookKind::ReturnString { value: raw })
            }
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum DebugAction {
    /// Fetch recent Android logcat lines from an instance.
    Logcat {
        instance: String,
        #[arg(long, default_value_t = 200)]
        limit: usize,
    },

    /// Fetch recent intercepted HTTP/HTTPS traffic from an instance.
    Http {
        instance: String,
        #[arg(long, default_value_t = 200)]
        limit: usize,
    },

    /// Install a runtime DEX method hook on an instance.
    HookAdd {
        instance: String,
        #[arg(long)]
        id: String,
        #[arg(long = "class")]
        class_name: String,
        #[arg(long = "method")]
        method_name: String,
        #[arg(long)]
        descriptor: Option<String>,
        #[arg(long, value_enum)]
        kind: CliHookKind,
        #[arg(long, allow_hyphen_values = true)]
        value: Option<String>,
        /// Install the hook in disabled state.
        #[arg(long)]
        disabled: bool,
    },

    /// Remove a runtime DEX method hook by ID.
    HookRemove { instance: String, hook_id: String },

    /// List active DEX method hooks for an instance.
    Hooks { instance: String },

    /// Enable or disable virtual privileged (`su`) mode for an instance.
    Privileged {
        instance: String,
        #[arg(action = clap::ArgAction::Set)]
        enabled: bool,
    },
}

/// Parse a comma-separated 3D float vector (`"x,y,z"`).
pub fn parse_vec3(raw: &str) -> ZydraResult<[f32; 3]> {
    let parts: Vec<&str> = raw.split(',').map(str::trim).collect();
    if parts.len() != 3 {
        return Err(ZydraError::Usage(format!(
            "expected 'x,y,z' 3-component vector, got '{}'",
            raw
        )));
    }
    let parse = |s: &str| {
        s.parse::<f32>()
            .map_err(|_| ZydraError::Usage(format!("invalid float component '{}' in '{}'", s, raw)))
    };
    Ok([parse(parts[0])?, parse(parts[1])?, parse(parts[2])?])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Cli {
        Cli::try_parse_from(args).unwrap_or_else(|e| panic!("failed to parse {:?}: {}", args, e))
    }

    #[test]
    fn parses_global_flags_and_daemon_commands() {
        let cli = parse(&["zydra", "--socket", "/tmp/test.sock", "--json", "status"]);
        assert_eq!(cli.socket, Some(PathBuf::from("/tmp/test.sock")));
        assert!(cli.json);
        assert!(matches!(cli.command, Command::Status));

        let cli = parse(&["zydra", "ram-budget"]);
        assert!(matches!(cli.command, Command::RamBudget));

        let cli = parse(&[
            "zydra",
            "daemon",
            "start",
            "--home",
            "/tmp/zh",
            "--api-bind",
            "127.0.0.1:8888",
            "--api-token",
            "secret",
            "--adb-port",
            "5038",
            "--sandbox",
            "--in-process",
        ]);
        match cli.command {
            Command::Daemon {
                action: DaemonAction::Start(a),
            } => {
                assert_eq!(a.home, Some(PathBuf::from("/tmp/zh")));
                assert_eq!(a.api_bind.as_deref(), Some("127.0.0.1:8888"));
                assert_eq!(a.api_token.as_deref(), Some("secret"));
                assert_eq!(a.adb_port, Some(5038));
                assert!(a.sandbox);
                assert!(a.in_process);
            }
            other => panic!("unexpected command: {:?}", other),
        }

        let cli = parse(&["zydra", "daemon", "stop"]);
        assert!(matches!(
            cli.command,
            Command::Daemon {
                action: DaemonAction::Stop
            }
        ));
    }

    #[test]
    fn parses_all_instance_and_package_subcommands() {
        let cli = parse(&[
            "zydra",
            "instance",
            "create",
            "demo",
            "--preset",
            "pixel-8-pro",
            "--max-ram-mb",
            "448",
            "--gc-heap-mb",
            "200",
        ]);
        match cli.command {
            Command::Instance {
                action:
                    InstanceAction::Create {
                        name,
                        preset,
                        max_ram_mb,
                        gc_heap_mb,
                    },
            } => {
                assert_eq!(name, "demo");
                assert_eq!(preset.as_deref(), Some("pixel-8-pro"));
                assert_eq!(max_ram_mb, Some(448));
                assert_eq!(gc_heap_mb, Some(200));
            }
            other => panic!("unexpected: {:?}", other),
        }

        assert!(matches!(
            parse(&["zydra", "instance", "list"]).command,
            Command::Instance {
                action: InstanceAction::List
            }
        ));
        assert!(matches!(
            parse(&["zydra", "instance", "get", "demo"]).command,
            Command::Instance {
                action: InstanceAction::Get { .. }
            }
        ));
        let start = parse(&[
            "zydra",
            "instance",
            "start",
            "demo",
            "--package",
            "com.example.app",
            "--headless",
            "--force",
        ]);
        match start.command {
            Command::Instance {
                action:
                    InstanceAction::Start {
                        id,
                        package,
                        headless,
                        force,
                        ..
                    },
            } => {
                assert_eq!(id, "demo");
                assert_eq!(package.as_deref(), Some("com.example.app"));
                assert!(headless);
                assert!(force);
            }
            other => panic!("unexpected: {:?}", other),
        }
        assert!(matches!(
            parse(&["zydra", "instance", "stop", "demo"]).command,
            Command::Instance {
                action: InstanceAction::Stop { .. }
            }
        ));
        assert!(matches!(
            parse(&["zydra", "instance", "clone", "demo", "demo2"]).command,
            Command::Instance {
                action: InstanceAction::Clone { .. }
            }
        ));
        assert!(matches!(
            parse(&["zydra", "instance", "delete", "demo"]).command,
            Command::Instance {
                action: InstanceAction::Delete { .. }
            }
        ));
        assert!(matches!(
            parse(&["zydra", "instance", "metrics", "demo"]).command,
            Command::Instance {
                action: InstanceAction::Metrics { .. }
            }
        ));

        // Package subcommands
        assert!(matches!(
            parse(&[
                "zydra",
                "package",
                "install",
                "demo",
                "/tmp/app.apk",
                "--grant-permissions"
            ])
            .command,
            Command::Package {
                action: PackageAction::Install {
                    grant_permissions: true,
                    ..
                }
            }
        ));
        assert!(matches!(
            parse(&["zydra", "package", "uninstall", "demo", "com.example.app"]).command,
            Command::Package {
                action: PackageAction::Uninstall { .. }
            }
        ));
        assert!(matches!(
            parse(&["zydra", "package", "list", "demo"]).command,
            Command::Package {
                action: PackageAction::List { .. }
            }
        ));
        assert!(matches!(
            parse(&[
                "zydra",
                "package",
                "launch",
                "demo",
                "com.example.app",
                "--activity",
                ".MainActivity"
            ])
            .command,
            Command::Package {
                action: PackageAction::Launch { .. }
            }
        ));
    }

    #[test]
    fn parses_input_screen_ui_snapshot_and_lease_subcommands() {
        assert!(matches!(
            parse(&["zydra", "input", "tap", "demo", "540", "1200"]).command,
            Command::Input {
                action: InputAction::Tap { .. }
            }
        ));
        assert!(matches!(
            parse(&[
                "zydra",
                "input",
                "swipe",
                "demo",
                "500",
                "1600",
                "500",
                "400",
                "--duration-ms",
                "250"
            ])
            .command,
            Command::Input {
                action: InputAction::Swipe {
                    duration_ms: 250,
                    ..
                }
            }
        ));
        assert!(matches!(
            parse(&["zydra", "input", "text", "demo", "hello world"]).command,
            Command::Input {
                action: InputAction::Text { .. }
            }
        ));
        assert!(matches!(
            parse(&["zydra", "input", "key", "demo", "66"]).command,
            Command::Input {
                action: InputAction::Key { keycode: 66, .. }
            }
        ));
        assert!(matches!(
            parse(&["zydra", "input", "back", "demo"]).command,
            Command::Input {
                action: InputAction::Back { .. }
            }
        ));
        assert!(matches!(
            parse(&["zydra", "input", "home", "demo"]).command,
            Command::Input {
                action: InputAction::Home { .. }
            }
        ));
        assert!(matches!(
            parse(&["zydra", "input", "rotate", "demo", "90"]).command,
            Command::Input {
                action: InputAction::Rotate { degrees: 90, .. }
            }
        ));

        // Screen & UI
        assert!(matches!(
            parse(&["zydra", "screen", "capture", "demo", "-o", "out.png"]).command,
            Command::Screen {
                action: ScreenAction::Capture {
                    output: Some(_),
                    ..
                }
            }
        ));
        assert!(matches!(
            parse(&["zydra", "ui", "dump", "demo", "--xml"]).command,
            Command::Ui {
                action: UiAction::Dump { xml: true, .. }
            }
        ));

        // Snapshots
        assert!(matches!(
            parse(&["zydra", "snapshot", "create", "demo", "clean"]).command,
            Command::Snapshot {
                action: SnapshotAction::Create { .. }
            }
        ));
        assert!(matches!(
            parse(&["zydra", "snapshot", "restore", "demo", "snap-1"]).command,
            Command::Snapshot {
                action: SnapshotAction::Restore { .. }
            }
        ));
        assert!(matches!(
            parse(&["zydra", "snapshot", "list", "demo"]).command,
            Command::Snapshot {
                action: SnapshotAction::List { .. }
            }
        ));
        assert!(matches!(
            parse(&["zydra", "snapshot", "delete", "demo", "snap-1"]).command,
            Command::Snapshot {
                action: SnapshotAction::Delete { .. }
            }
        ));

        // Leases
        assert!(matches!(
            parse(&[
                "zydra",
                "lease",
                "acquire",
                "claude-agent",
                "--source",
                "golden",
                "--ttl",
                "120"
            ])
            .command,
            Command::Lease {
                action: LeaseAction::Acquire {
                    ttl: Some(120),
                    visible: false,
                    ..
                }
            }
        ));
        assert!(matches!(
            parse(&["zydra", "lease", "release", "lease-123"]).command,
            Command::Lease {
                action: LeaseAction::Release { .. }
            }
        ));
        assert!(matches!(
            parse(&["zydra", "lease", "list"]).command,
            Command::Lease {
                action: LeaseAction::List
            }
        ));
    }

    #[test]
    fn parses_device_debug_and_mcp_subcommands() {
        // Negative longitude works cleanly
        let gps = parse(&[
            "zydra",
            "device",
            "gps",
            "demo",
            "37.7749",
            "-122.4194",
            "--altitude",
            "22.5",
        ]);
        match gps.command {
            Command::Device {
                action:
                    DeviceAction::Gps {
                        latitude,
                        longitude,
                        altitude,
                        ..
                    },
            } => {
                assert!((latitude - 37.7749).abs() < 1e-6);
                assert!((longitude - (-122.4194)).abs() < 1e-6);
                assert!((altitude - 22.5).abs() < 1e-6);
            }
            other => panic!("unexpected: {:?}", other),
        }

        assert!(matches!(
            parse(&[
                "zydra",
                "device",
                "sensors",
                "demo",
                "--battery",
                "72",
                "--charging",
                "false",
                "--accel",
                "0.0,9.81,-0.1",
                "--orientation",
                "90"
            ])
            .command,
            Command::Device {
                action: DeviceAction::Sensors {
                    battery: Some(72),
                    charging: Some(false),
                    orientation: Some(90),
                    ..
                }
            }
        ));

        assert!(matches!(
            parse(&[
                "zydra",
                "device",
                "network",
                "demo",
                "--proxy-kind",
                "http",
                "--proxy-host",
                "127.0.0.1",
                "--proxy-port",
                "8080",
                "--mitm",
                "true",
                "--ssl-pinning-bypass",
                "true"
            ])
            .command,
            Command::Device {
                action: DeviceAction::Network {
                    proxy_kind: Some(CliProxyKind::Http),
                    proxy_port: Some(8080),
                    mitm: Some(true),
                    ssl_pinning_bypass: Some(true),
                    ..
                }
            }
        ));

        assert!(matches!(
            parse(&[
                "zydra",
                "device",
                "identity",
                "demo",
                "--preset",
                "samsung-galaxy-s24",
                "--locale",
                "vi-VN"
            ])
            .command,
            Command::Device {
                action: DeviceAction::Identity { .. }
            }
        ));

        // Debug subcommands
        assert!(matches!(
            parse(&["zydra", "debug", "logcat", "demo", "--limit", "50"]).command,
            Command::Debug {
                action: DebugAction::Logcat { limit: 50, .. }
            }
        ));
        assert!(matches!(
            parse(&["zydra", "debug", "http", "demo", "--limit", "25"]).command,
            Command::Debug {
                action: DebugAction::Http { limit: 25, .. }
            }
        ));
        let hook_add = parse(&[
            "zydra",
            "debug",
            "hook-add",
            "demo",
            "--id",
            "h1",
            "--class",
            "com.app.Auth",
            "--method",
            "isRooted",
            "--kind",
            "return-bool",
            "--value",
            "false",
        ]);
        match hook_add.command {
            Command::Debug {
                action:
                    DebugAction::HookAdd {
                        id,
                        kind,
                        value,
                        disabled,
                        ..
                    },
            } => {
                assert_eq!(id, "h1");
                assert!(!disabled);
                assert_eq!(
                    kind.into_hook_kind(value).unwrap(),
                    HookKind::ReturnBool { value: false }
                );
            }
            other => panic!("unexpected: {:?}", other),
        }
        assert!(matches!(
            parse(&["zydra", "debug", "hook-remove", "demo", "h1"]).command,
            Command::Debug {
                action: DebugAction::HookRemove { .. }
            }
        ));
        assert!(matches!(
            parse(&["zydra", "debug", "hooks", "demo"]).command,
            Command::Debug {
                action: DebugAction::Hooks { .. }
            }
        ));
        assert!(matches!(
            parse(&["zydra", "debug", "privileged", "demo", "true"]).command,
            Command::Debug {
                action: DebugAction::Privileged { enabled: true, .. }
            }
        ));

        // MCP
        assert!(matches!(
            parse(&["zydra", "mcp"]).command,
            Command::Mcp
        ));

        // Vector parser
        assert_eq!(parse_vec3("1.5, -2.0, 9.81").unwrap(), [1.5, -2.0, 9.81]);
        assert!(parse_vec3("1.5, 2.0").is_err());
    }
}

//! VM-free Mac.apk-style Android bytecode execution host (`dex2jvm` + OpenJDK ARM64 +
//! clean-room Apache-2.0 `zydra-android-framework.jar`).
//!
//! Translates an installed APK's `classes*.dex` into standard JVM `.class` bytecode (cached
//! under `/data/app/<pkg>/classes.jvm.jar`), boots the real Android `Application` and
//! `Activity` (including Jetpack Compose / Material3 / View hierarchies) inside a headless
//! OpenJDK ARM64 subprocess (`com.zydra.runtime.ZydraJvmHost`), and bridges PNG frames,
//! touch/key/text/back/GPS events, UI tree dumps, and Logcat over NDJSON stdin/stdout.

use crate::bridge::now_timestamp_ms;
use base64::Engine as _;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::time::{Instant, UNIX_EPOCH};
use tracing::{debug, info, warn};
use zydra_bionic::LogRingBuffer;
use zydra_types::{
    DeviceIdentity, GpsPoint, InputEvent, LogEntry, LogLevel, Rect, UiNode, ZydraError,
    ZydraResult,
};

/// Discovered host JDK + Zydra clean-room runtime JAR locations.
#[derive(Debug, Clone)]
pub struct JvmHostEnvironment {
    pub java_bin: PathBuf,
    pub dex2jvm_jar: PathBuf,
    pub framework_jar: PathBuf,
    pub android_sdk_jar: Option<PathBuf>,
}

impl JvmHostEnvironment {
    /// Auto-locate OpenJDK 21+, `dex2jvm.jar`, `zydra-android-framework.jar`, and optional
    /// host `android.jar` fallback classpath tail.
    pub fn discover() -> Option<Self> {
        if std::env::var("ZYDRA_DISABLE_JVM_HOST")
            .ok()
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        {
            return None;
        }
        let java_bin = find_java_binary()?;
        let (dex2jvm_jar, framework_jar) = find_runtime_jars()?;
        let android_sdk_jar = find_optional_android_jar();
        Some(Self {
            java_bin,
            dex2jvm_jar,
            framework_jar,
            android_sdk_jar,
        })
    }
}

/// Parameters required to launch an installed APK inside [`JvmAppSession`].
#[derive(Debug, Clone)]
pub struct JvmLaunchSpec {
    pub instance_id: String,
    pub package_name: String,
    pub activity_class: String,
    pub application_class: Option<String>,
    pub providers: Vec<String>,
    pub apk_path: PathBuf,
    pub rootfs_dir: PathBuf,
    pub width: u32,
    pub height: u32,
    pub identity: DeviceIdentity,
}

/// Live headless OpenJDK ARM64 session hosting a single running Android APK.
pub struct JvmAppSession {
    package_name: String,
    activity_class: String,
    width: u32,
    height: u32,
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    last_png: Vec<u8>,
    logs: Arc<LogRingBuffer>,
    boot_error: Option<String>,
}

#[derive(Debug)]
struct JvmEventEnvelope {
    event: String,
    width: u32,
    height: u32,
    png_base64: Option<String>,
    boot_error: Option<String>,
    level: Option<String>,
    tag: Option<String>,
    message: Option<String>,
    tree: Option<serde_json::Value>,
}

impl JvmEventEnvelope {
    fn from_value(v: &serde_json::Value) -> Option<Self> {
        let obj = v.as_object()?;
        let event = obj.get("event")?.as_str()?.to_string();
        Some(Self {
            event,
            width: obj.get("width").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            height: obj.get("height").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            png_base64: obj
                .get("png_base64")
                .and_then(|x| x.as_str())
                .map(ToString::to_string),
            boot_error: obj
                .get("boot_error")
                .and_then(|x| x.as_str())
                .map(ToString::to_string),
            level: obj
                .get("level")
                .and_then(|x| x.as_str())
                .map(ToString::to_string),
            tag: obj
                .get("tag")
                .and_then(|x| x.as_str())
                .map(ToString::to_string),
            message: obj
                .get("message")
                .and_then(|x| x.as_str())
                .map(ToString::to_string),
            tree: obj.get("tree").cloned(),
        })
    }
}

fn parse_jvm_ui_node(v: &serde_json::Value, package_name: &str, index: usize) -> UiNode {
    let class_name = v
        .get("class_name")
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("android.view.View")
        .to_string();
    let resource_id = v
        .get("resource_id")
        .and_then(|x| x.as_str())
        .unwrap_or_default()
        .to_string();
    let text = v
        .get("text")
        .and_then(|x| x.as_str())
        .unwrap_or_default()
        .to_string();
    let content_desc = v
        .get("content_desc")
        .and_then(|x| x.as_str())
        .unwrap_or_default()
        .to_string();
    let mut b = [0i32; 4];
    if let Some(arr) = v.get("bounds").and_then(|x| x.as_array()) {
        for (i, slot) in b.iter_mut().enumerate() {
            *slot = arr.get(i).and_then(|n| n.as_i64()).unwrap_or(0) as i32;
        }
    }
    let clickable = v
        .get("clickable")
        .and_then(|x| x.as_bool())
        .unwrap_or(false);
    let enabled = v.get("enabled").and_then(|x| x.as_bool()).unwrap_or(true);
    let focused = v.get("focused").and_then(|x| x.as_bool()).unwrap_or(false);
    let children = v
        .get("children")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .enumerate()
                .map(|(i, c)| parse_jvm_ui_node(c, package_name, i))
                .collect()
        })
        .unwrap_or_default();

    UiNode {
        index,
        class_name,
        package: package_name.to_string(),
        resource_id,
        text,
        content_desc,
        bounds: Rect::new(b[0], b[1], b[2], b[3]),
        clickable,
        enabled,
        focused,
        scrollable: false,
        checked: false,
        children,
    }
}

impl JvmAppSession {
    /// Translate `spec.apk_path` via `dex2jvm` (cached) and boot `com.zydra.runtime.ZydraJvmHost`.
    pub fn launch(
        env: &JvmHostEnvironment,
        spec: &JvmLaunchSpec,
        logs: Arc<LogRingBuffer>,
    ) -> ZydraResult<Self> {
        let converted_jar = ensure_translated_jar(env, &spec.apk_path, &logs)?;

        let mut cp_parts: Vec<String> = vec![
            env.framework_jar.to_string_lossy().into_owned(),
            converted_jar.to_string_lossy().into_owned(),
            spec.apk_path.to_string_lossy().into_owned(),
        ];
        if let Some(android_jar) = &env.android_sdk_jar {
            cp_parts.push(android_jar.to_string_lossy().into_owned());
        }
        let classpath = cp_parts.join(":");

        let mut cmd = Command::new(&env.java_bin);
        cmd.arg("-Djava.awt.headless=true")
            .arg("-Xmx768m")
            .arg("-XX:+UseG1GC")
            .arg("-cp")
            .arg(&classpath)
            .arg("com.zydra.runtime.ZydraJvmHost")
            .arg("--instance-id")
            .arg(&spec.instance_id)
            .arg("--package")
            .arg(&spec.package_name)
            .arg("--activity")
            .arg(&spec.activity_class)
            .arg("--apk")
            .arg(&spec.apk_path)
            .arg("--rootfs")
            .arg(&spec.rootfs_dir)
            .arg("--width")
            .arg(spec.width.to_string())
            .arg("--height")
            .arg(spec.height.to_string())
            .arg("--dpi")
            .arg(spec.identity.density_dpi.to_string())
            .arg("--model")
            .arg(&spec.identity.model)
            .arg("--manufacturer")
            .arg(&spec.identity.manufacturer)
            .arg("--brand")
            .arg(&spec.identity.brand)
            .arg("--device")
            .arg(&spec.identity.device)
            .arg("--fingerprint")
            .arg(&spec.identity.fingerprint)
            .arg("--android-id")
            .arg(&spec.identity.android_id)
            .arg("--serial")
            .arg(&spec.identity.serial)
            .arg("--pump-frames")
            .arg("24")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());

        if let Some(app_cls) = &spec.application_class {
            if !app_cls.is_empty() {
                cmd.arg("--application").arg(app_cls);
            }
        }
        if !spec.providers.is_empty() {
            cmd.arg("--providers").arg(spec.providers.join(","));
        }

        info!(
            package = %spec.package_name,
            activity = %spec.activity_class,
            java = %env.java_bin.display(),
            "spawning headless ZydraJvmHost"
        );

        let mut child = cmd.spawn().map_err(|err| {
            ZydraError::Runtime(format!(
                "failed to spawn ZydraJvmHost ({}): {err}",
                env.java_bin.display()
            ))
        })?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| ZydraError::Runtime("ZydraJvmHost stdin unavailable".into()))?;
        let stdout = BufReader::new(
            child
                .stdout
                .take()
                .ok_or_else(|| ZydraError::Runtime("ZydraJvmHost stdout unavailable".into()))?,
        );

        let mut session = Self {
            package_name: spec.package_name.clone(),
            activity_class: spec.activity_class.clone(),
            width: spec.width,
            height: spec.height,
            child,
            stdin,
            stdout,
            last_png: Vec::new(),
            logs,
            boot_error: None,
        };

        let ready = session.read_until_event("ready")?;
        session.boot_error = ready.boot_error;
        if ready.width > 0 && ready.height > 0 {
            session.width = ready.width;
            session.height = ready.height;
        }
        if let Some(b64) = ready.png_base64 {
            if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&b64) {
                if !bytes.is_empty() {
                    session.last_png = bytes;
                }
            }
        }

        if let Some(err) = &session.boot_error {
            warn!(
                package = %session.package_name,
                activity = %session.activity_class,
                error = %err,
                "ZydraJvmHost reported boot_error"
            );
        }

        Ok(session)
    }

    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    pub fn activity_class(&self) -> &str {
        &self.activity_class
    }

    pub fn boot_error(&self) -> Option<&str> {
        self.boot_error.as_deref()
    }

    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn last_png(&self) -> &[u8] {
        &self.last_png
    }

    /// Capture a live rendered PNG frame from the running Android/Compose hierarchy.
    pub fn capture_png(&mut self, pump: u32) -> ZydraResult<(u32, u32, Vec<u8>)> {
        let payload = serde_json::json!({
            "cmd": "capture_png",
            "pump": pump.clamp(1, 60),
        });
        self.send_json(&payload)?;
        let ev = self.read_until_event("frame")?;
        if ev.width > 0 && ev.height > 0 {
            self.width = ev.width;
            self.height = ev.height;
        }
        if let Some(b64) = ev.png_base64 {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(&b64)
                .map_err(|e| ZydraError::Protocol(format!("invalid JVM PNG base64: {e}")))?;
            if !bytes.is_empty() {
                self.last_png = bytes;
            }
        }
        Ok((self.width, self.height, self.last_png.clone()))
    }

    /// Forward an [`InputEvent`] into the running Android Activity and refresh the frame.
    pub fn send_input(&mut self, event: &InputEvent) -> ZydraResult<()> {
        let payload = match event {
            InputEvent::Tap { x, y } => serde_json::json!({ "cmd": "tap", "x": x, "y": y }),
            InputEvent::TouchDown { x, y, .. } => {
                serde_json::json!({ "cmd": "touch_down", "x": x, "y": y })
            }
            InputEvent::TouchMove { x, y, .. } => {
                serde_json::json!({ "cmd": "touch_move", "x": x, "y": y })
            }
            InputEvent::TouchUp { x, y, .. } => {
                serde_json::json!({ "cmd": "touch_up", "x": x, "y": y })
            }
            InputEvent::Swipe {
                x1, y1, x2, y2, ..
            } => serde_json::json!({
                "cmd": "swipe",
                "x1": x1, "y1": y1, "x2": x2, "y2": y2,
            }),
            InputEvent::Back => serde_json::json!({ "cmd": "back" }),
            InputEvent::Key { keycode, .. } => {
                serde_json::json!({ "cmd": "key", "keycode": keycode })
            }
            InputEvent::Text { text } => serde_json::json!({ "cmd": "text", "text": text }),
            InputEvent::Home | InputEvent::Recents | InputEvent::Rotate { .. } => return Ok(()),
        };
        self.send_json(&payload)?;
        let ev = self.read_until_event("frame")?;
        if let Some(b64) = ev.png_base64 {
            if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&b64) {
                if !bytes.is_empty() {
                    self.last_png = bytes;
                }
            }
        }
        Ok(())
    }

    /// Resize the virtual screen buffer (e.g. on orientation rotation).
    pub fn resize(&mut self, width: u32, height: u32) -> ZydraResult<()> {
        let payload = serde_json::json!({
            "cmd": "resize",
            "width": width,
            "height": height,
        });
        self.send_json(&payload)?;
        let ev = self.read_until_event("frame")?;
        self.width = if ev.width > 0 { ev.width } else { width };
        self.height = if ev.height > 0 { ev.height } else { height };
        if let Some(b64) = ev.png_base64 {
            if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&b64) {
                if !bytes.is_empty() {
                    self.last_png = bytes;
                }
            }
        }
        Ok(())
    }

    /// Forward updated GPS coordinates to the running app's `LocationManager`.
    pub fn update_gps(&mut self, gps: GpsPoint) -> ZydraResult<()> {
        let payload = serde_json::json!({
            "cmd": "gps",
            "lat": gps.latitude,
            "lon": gps.longitude,
        });
        self.send_json(&payload)?;
        let _ = self.read_until_event("ack")?;
        Ok(())
    }

    /// Dump the live Android `View` hierarchy as a [`UiNode`].
    pub fn dump_ui_tree(&mut self) -> ZydraResult<UiNode> {
        let payload = serde_json::json!({ "cmd": "dump_ui_tree" });
        self.send_json(&payload)?;
        let ev = self.read_until_event("ui_tree")?;
        Ok(ev
            .tree
            .as_ref()
            .map(|t| parse_jvm_ui_node(t, &self.package_name, 0))
            .unwrap_or_else(|| UiNode {
                index: 0,
                class_name: "android.view.View".to_string(),
                package: self.package_name.clone(),
                resource_id: String::new(),
                text: String::new(),
                content_desc: String::new(),
                bounds: Rect::new(0, 0, self.width as i32, self.height as i32),
                clickable: false,
                enabled: true,
                focused: false,
                scrollable: false,
                checked: false,
                children: Vec::new(),
            }))
    }

    /// Cleanly ask `ZydraJvmHost` to destroy the Activity and exit.
    pub fn shutdown(&mut self) {
        let _ = self.send_json(&serde_json::json!({ "cmd": "shutdown" }));
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn send_json(&mut self, value: &serde_json::Value) -> ZydraResult<()> {
        let mut line = serde_json::to_string(value)
            .map_err(|e| ZydraError::Protocol(format!("serialize JVM cmd: {e}")))?;
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .and_then(|_| self.stdin.flush())
            .map_err(|e| ZydraError::Runtime(format!("ZydraJvmHost stdin broken: {e}")))
    }

    fn read_until_event(&mut self, expected: &str) -> ZydraResult<JvmEventEnvelope> {
        let mut line = String::new();
        loop {
            line.clear();
            let n = self
                .stdout
                .read_line(&mut line)
                .map_err(|e| ZydraError::Runtime(format!("ZydraJvmHost stdout read error: {e}")))?;
            if n == 0 {
                return Err(ZydraError::Runtime(format!(
                    "ZydraJvmHost exited before emitting '{expected}'"
                )));
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) else {
                debug!(raw = trimmed, "ignored non-JSON line from ZydraJvmHost");
                continue;
            };
            let Some(env) = JvmEventEnvelope::from_value(&val) else {
                continue;
            };
            if env.event == "log" {
                let level = match env.level.as_deref() {
                    Some("V") => LogLevel::Verbose,
                    Some("D") => LogLevel::Debug,
                    Some("W") => LogLevel::Warn,
                    Some("E") | Some("A") => LogLevel::Error,
                    _ => LogLevel::Info,
                };
                let pid = self.child.id();
                self.logs.push(LogEntry {
                    timestamp_ms: now_timestamp_ms(),
                    level,
                    tag: env.tag.unwrap_or_else(|| "ZydraJvm".to_string()),
                    pid,
                    tid: pid,
                    message: env.message.unwrap_or_default(),
                });
                continue;
            }
            if env.event == expected {
                return Ok(env);
            }
        }
    }
}

impl Drop for JvmAppSession {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Convert `apk_path` (`classes*.dex` -> JVM `.class` bytecode) via Apache-2.0 `dex2jvm`,
/// caching the output next to `base.apk` as `classes.jvm.jar` keyed by APK size & mtime.
pub fn ensure_translated_jar(
    env: &JvmHostEnvironment,
    apk_path: &Path,
    logs: &Arc<LogRingBuffer>,
) -> ZydraResult<PathBuf> {
    let parent = apk_path
        .parent()
        .ok_or_else(|| ZydraError::Runtime("APK path has no parent directory".into()))?;
    let cached_jar = parent.join("classes.jvm.jar");
    let meta_path = parent.join("classes.jvm.meta");

    let apk_meta = std::fs::metadata(apk_path).map_err(|e| {
        ZydraError::NotFound(format!("unable to stat APK '{}': {e}", apk_path.display()))
    })?;
    let mtime_secs = apk_meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    let fingerprint = format!("{}:{mtime_secs}", apk_meta.len());

    if cached_jar.is_file() {
        if let Ok(saved) = std::fs::read_to_string(&meta_path) {
            if saved.trim() == fingerprint {
                debug!(jar = %cached_jar.display(), "reusing cached dex2jvm translation");
                return Ok(cached_jar);
            }
        }
    }

    let tmp_jar = parent.join("classes.jvm.jar.tmp");
    let _ = std::fs::remove_file(&tmp_jar);
    let started = Instant::now();

    let pid = std::process::id();
    logs.push(LogEntry {
        timestamp_ms: now_timestamp_ms(),
        level: LogLevel::Info,
        tag: "ZydraDex2Jvm".to_string(),
        pid,
        tid: pid,
        message: format!("Translating DEX bytecode via dex2jvm for {}", apk_path.display()),
    });

    let output = Command::new(&env.java_bin)
        .arg("-Djava.awt.headless=true")
        .arg("-Xmx2g")
        .arg("-jar")
        .arg(&env.dex2jvm_jar)
        .arg(apk_path)
        .arg(&tmp_jar)
        .output()
        .map_err(|e| ZydraError::Runtime(format!("failed to invoke dex2jvm: {e}")))?;

    if !output.status.success() || !tmp_jar.is_file() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let _ = std::fs::remove_file(&tmp_jar);
        return Err(ZydraError::Runtime(format!(
            "dex2jvm failed (status {:?}): {}",
            output.status.code(),
            stderr.trim()
        )));
    }

    std::fs::rename(&tmp_jar, &cached_jar)
        .map_err(|e| ZydraError::Runtime(format!("commit classes.jvm.jar failed: {e}")))?;
    let _ = std::fs::write(&meta_path, &fingerprint);

    let elapsed_ms = started.elapsed().as_millis();
    logs.push(LogEntry {
        timestamp_ms: now_timestamp_ms(),
        level: LogLevel::Info,
        tag: "ZydraDex2Jvm".to_string(),
        pid,
        tid: pid,
        message: format!("Translated DEX -> JVM JAR in {elapsed_ms} ms"),
    });

    Ok(cached_jar)
}

fn find_java_binary() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(custom) = std::env::var("ZYDRA_JAVA_HOME") {
        candidates.push(PathBuf::from(custom).join("bin/java"));
    }
    if let Ok(java_home) = std::env::var("JAVA_HOME") {
        candidates.push(PathBuf::from(java_home).join("bin/java"));
    }
    candidates.extend([
        PathBuf::from("/opt/homebrew/opt/openjdk/libexec/openjdk.jdk/Contents/Home/bin/java"),
        PathBuf::from("/opt/homebrew/opt/openjdk@21/libexec/openjdk.jdk/Contents/Home/bin/java"),
        PathBuf::from("/opt/homebrew/opt/openjdk@23/libexec/openjdk.jdk/Contents/Home/bin/java"),
        PathBuf::from("/usr/local/opt/openjdk/libexec/openjdk.jdk/Contents/Home/bin/java"),
        PathBuf::from("/usr/local/opt/openjdk@21/libexec/openjdk.jdk/Contents/Home/bin/java"),
    ]);

    if let Ok(out) = Command::new("/usr/libexec/java_home").output() {
        if out.status.success() {
            let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !p.is_empty() {
                candidates.push(PathBuf::from(p).join("bin/java"));
            }
        }
    }

    for cand in candidates {
        if cand.is_file() {
            return Some(cand);
        }
    }

    if let Ok(out) = Command::new("which").arg("java").output() {
        if out.status.success() {
            let p = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
            if p.is_file()
                && Command::new(&p)
                    .arg("-version")
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success())
            {
                return Some(p);
            }
        }
    }
    None
}

fn find_runtime_jars() -> Option<(PathBuf, PathBuf)> {
    let mut search_dirs: Vec<PathBuf> = Vec::new();
    if let Ok(dir) = std::env::var("ZYDRA_RUNTIME_DIR") {
        search_dirs.push(PathBuf::from(dir));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            // Inside Zydra.app/Contents/MacOS/ or Zydra.app/Contents/Helpers/
            search_dirs.push(exe_dir.join("../Resources/runtime"));
            search_dirs.push(exe_dir.join("runtime"));
        }
        // Walk ancestors looking for workspace `runtime/`
        for anc in exe.ancestors().take(8) {
            search_dirs.push(anc.join("runtime"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        for anc in cwd.ancestors().take(6) {
            search_dirs.push(anc.join("runtime"));
        }
    }
    let manifest_workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    search_dirs.push(manifest_workspace.join("runtime"));

    if let Ok(home) = std::env::var("HOME") {
        search_dirs.push(PathBuf::from(home).join(".zydra/runtime"));
    }

    for dir in search_dirs {
        // Bundled layout: <dir>/dex2jvm.jar & <dir>/zydra-android-framework.jar
        let bundled_d2j = dir.join("dex2jvm.jar");
        let bundled_fw = dir.join("zydra-android-framework.jar");
        if bundled_d2j.is_file() && bundled_fw.is_file() {
            return Some((bundled_d2j, bundled_fw));
        }
        // Workspace build layout: <dir>/dex2jvm/build/dex2jvm.jar & <dir>/android-framework/build/...
        let dev_d2j = dir.join("dex2jvm/build/dex2jvm.jar");
        let dev_fw = dir.join("android-framework/build/zydra-android-framework.jar");
        if dev_d2j.is_file() && dev_fw.is_file() {
            return Some((dev_d2j, dev_fw));
        }
    }
    None
}

fn find_optional_android_jar() -> Option<PathBuf> {
    let mut sdk_roots = Vec::new();
    for var in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Ok(p) = std::env::var(var) {
            sdk_roots.push(PathBuf::from(p));
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        sdk_roots.push(PathBuf::from(home).join("Library/Android/sdk"));
    }
    let mut best: Option<(u32, PathBuf)> = None;
    for root in sdk_roots {
        let platforms = root.join("platforms");
        let Ok(entries) = std::fs::read_dir(platforms) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let api_num: u32 = name
                .strip_prefix("android-")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let jar = entry.path().join("android.jar");
            if jar.is_file() && best.as_ref().is_none_or(|(b, _)| api_num > *b) {
                best = Some((api_num, jar));
            }
        }
    }
    best.map(|(_, p)| p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{WorkerRuntime, WorkerRuntimeConfig};
    use zydra_proto::{WorkerCommand, WorkerEvent};
    use zydra_types::{InstanceProfile, LaunchMode};

    #[test]
    fn discovers_host_jdk_and_clean_room_runtime_jars() {
        let Some(env) = JvmHostEnvironment::discover() else {
            // Skip cleanly on fresh checkouts where runtime/dex2jvm/build.sh and
            // runtime/android-framework/build.sh have not been compiled yet.
            return;
        };
        assert!(env.java_bin.is_file(), "java binary missing: {:?}", env.java_bin);
        assert!(
            env.dex2jvm_jar.is_file(),
            "dex2jvm.jar missing: {:?}",
            env.dex2jvm_jar
        );
        assert!(
            env.framework_jar.is_file(),
            "zydra-android-framework.jar missing: {:?}",
            env.framework_jar
        );
    }

    #[tokio::test]
    async fn worker_runtime_boots_external_compose_apk_via_jvm_host_when_configured() {
        let Ok(apk_env) = std::env::var("ZYDRA_TEST_COMPOSE_APK") else {
            return;
        };
        let Ok(package) = std::env::var("ZYDRA_TEST_COMPOSE_PACKAGE") else {
            return;
        };
        let apk_path = PathBuf::from(apk_env);
        if !apk_path.is_file() || JvmHostEnvironment::discover().is_none() {
            return;
        }

        let tmp_dir = std::env::temp_dir().join(format!(
            "zydra-jvm-e2e-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).expect("create temp rootfs");

        let profile = InstanceProfile::new("JVM E2E", tmp_dir.clone());
        let cfg = WorkerRuntimeConfig::new(profile, false);
        let mut runtime = WorkerRuntime::new(cfg).expect("create WorkerRuntime");

        // 1. Install the configured Compose APK
        runtime
            .handle_command(WorkerCommand::InstallApk { apk_path })
            .await
            .expect("install external APK");

        // 2. Launch directly -> must translate via dex2jvm and boot ZydraJvmHost natively
        runtime
            .handle_command(WorkerCommand::Launch {
                mode: LaunchMode::DirectApk {
                    package,
                    activity: None,
                },
            })
            .await
            .expect("launch external DirectApk");
        assert!(
            runtime.active_uses_jvm_host(),
            "external Compose APK must run natively on ZydraJvmHost"
        );

        // 3. Capture real PNG straight from WorkerRuntime
        let events = runtime
            .handle_command(WorkerCommand::CapturePng)
            .await
            .expect("capture PNG from ZydraJvmHost");
        let png_b64 = events
            .iter()
            .find_map(|e| match e {
                WorkerEvent::PngCaptured { png_base64, .. } => Some(png_base64.clone()),
                _ => None,
            })
            .expect("PngCaptured event");
        let png_bytes = base64::engine::general_purpose::STANDARD
            .decode(&png_b64)
            .expect("decode PNG base64");
        let img = image::load_from_memory(&png_bytes).expect("valid PNG image");
        assert_eq!(img.width(), 1080);
        assert_eq!(img.height(), 2400);
        let rgba = img.to_rgba8();
        let non_white = rgba
            .pixels()
            .filter(|p| p[0] < 245 || p[1] < 245 || p[2] < 245)
            .count();
        assert!(
            non_white > 100_000,
            "expected rich rendered Compose screen, got only {non_white} non-white pixels"
        );

        // 4. Dump live UI tree -> must contain live AndroidComposeView
        let tree_evts = runtime
            .handle_command(WorkerCommand::DumpUiTree)
            .await
            .expect("dump UI tree");
        let tree_xml = tree_evts
            .iter()
            .find_map(|e| match e {
                WorkerEvent::UiTree { root } => Some(root.to_uiautomator_xml()),
                _ => None,
            })
            .expect("UiTree event");
        assert!(
            tree_xml.contains("AndroidComposeView"),
            "expected live AndroidComposeView in UI tree, got:\n{tree_xml}"
        );

        // 5. Press Home -> cleanly exits JVM host and returns to Mini-Launcher
        runtime
            .handle_command(WorkerCommand::SendInput {
                event: InputEvent::Home,
            })
            .await
            .expect("send Home");
        assert!(
            !runtime.active_uses_jvm_host(),
            "pressing Home should return to Mini-Launcher"
        );

        runtime.shutdown().await;
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}

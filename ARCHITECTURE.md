# Zydra — System Architecture & Engineering Specification

> Clean-room native Android 14 (API 34) application runtime and multi-instance control plane for Apple Silicon Macs (macOS 26.4+), written in Rust + GPUI.

## 1. Design Philosophy & Hard Technical Budgets

Zydra fuses the **daemon-first multi-instance / AI-agent control plane** philosophy of `jidr` with the **VM-free native Apple Silicon execution** model of `Mac.apk` — built completely **clean-room in Rust** under **Apache-2.0** (zero Docker, Kiri, QEMU, Linux kernel, JVM, AGPL, or GPL runtime dependencies).

| Target Metric | Hard Budget | Primary Engineering Mechanism |
|---|---|---|
| Per-instance RAM (simple APK) | **< 500 MB** (target 60–220 MB) | Custom Rust DEX VM + bounded per-instance GC heap (`zydra-gc`), zero JVM overhead, shared read-only `mmap` for `libcore` & `framework-res`, lazy headless rendering |
| Cold boot time (direct APK launch) | **< 2.0 s** (target 200–700 ms) | Pre-parsed DEX & Cranelift AOT cache at install time, app-centric direct Activity launch without full Android OS boot, APFS `clonefile(2)` instance cloning (< 50 ms) |
| Concurrent fleet density | **10–20 instances on 16 GB RAM** | Global `RamBudget` guard in `zydrad`, paused GPU compositing when off-screen/headless, per-instance GC heap caps, worker `rlimit` watchdog |
| Security isolation | **3-Layer Defense-in-Depth** | (1) Separate `zydra-worker` OS process + macOS Seatbelt SBPL; (2) Virtual RootFS jail in Bionic/Java IO shims; (3) Per-instance HTTP/SOCKS5 proxy + device identity virtualization |
| Host platform floor | **macOS 26.4+ Apple Silicon (`arm64-v8a`)** | Uses `com.apple.security.custom-x18-abi-toggle` entitlement for native Android ARM64 ELF `.so` execution; drops legacy ARM32 |

---

## 2. Layered Crate Architecture (33 Workspace Crates)

```
┌──────────────────────────────────────────────────────────────────────────────┐
│ LAYER 3 — Applications & Packaging (apps/* + xtask)                          │
│  zydra-desktop (Zydra.app GPUI) · zydra-daemon-bin (zydrad)                  │
│  zydra-cli (zydra + zydra mcp)  · zydra-worker (sandboxed instance host)     │
├──────────────────────────────────────────────────────────────────────────────┤
│ LAYER 2 — Control Plane & GPUI Interface                                     │
│  Lane G: zydra-daemon · zydra-client · zydra-adb · zydra-api · zydra-mcp     │
│  Lane H: zydra-theme (DESIGN.md) · zydra-ui-fleet · zydra-ui-player          │
├──────────────────────────────────────────────────────────────────────────────┤
│ LAYER 1 — Clean-Room Runtime, Rendering & Sandbox Engines (6 Parallel Lanes) │
│  Lane A (DEX):     zydra-apk · zydra-dex                                     │
│  Lane B (VM):      zydra-gc · zydra-interp · zydra-jit · zydra-jdwp          │
│  Lane C (Native):  zydra-elf · zydra-bionic · zydra-shims                    │
│  Lane D (Android): zydra-fw-core · zydra-fw-ui · zydra-fw-web · zydra-fw-gms │
│  Lane E (Render):  zydra-render-2d · zydra-render-gles · zydra-media         │
│  Lane F (System):  zydra-vfs · zydra-sandbox · zydra-net · zydra-device      │
├──────────────────────────────────────────────────────────────────────────────┤
│ LAYER 0 — Frozen Contract Crates (Zero heavy deps, shared across all lanes)  │
│  zydra-types · zydra-proto · zydra-abi                                       │
└──────────────────────────────────────────────────────────────────────────────┘
```

---

## 3. Core Subsystem Designs

### 3.1 Hybrid App-Centric Virtual Device Profile
Each instance in `~/.zydra/instances/<instance-id>/` is an isolated virtual Android 14 (API 34) device profile:
- `profile.json`: `DeviceProfile` (`Build.*`, `ANDROID_ID`, screen size/DPI, locale, timezone, RAM limit, network/proxy config, GPS/sensors).
- `rootfs/`: Virtual Android filesystem (`/data/app`, `/data/data/<pkg>`, `/sdcard`, `/system/build.prop`, `/proc`).
- `aot-cache/`: Pre-compiled Cranelift native code artifacts per installed APK.
- `snapshots/`: Instant APFS copy-on-write (`clonefile(2)`) rootfs snapshots (< 50 ms clone, minimal extra disk usage).
- Execution supports both **direct APK boot** (`zydra start <id> --package com.example.app`) and an ultra-lightweight built-in **mini-launcher** Activity when started without a target package.

### 3.2 Clean-Room Rust DEX VM + Cranelift JIT/AOT + JDWP + Hooks
- **`zydra-apk`**: Unpacks `.apk`, `.apks`, `.xapk`, `.apkm` split bundles; parses binary `AndroidManifest.xml` (AXML) and `resources.arsc` (ARSC).
- **`zydra-dex`**: Parses DEX 035–041 files into immutable class/method/field metadata and verified register-based Dalvik bytecode IR.
- **`zydra-gc`**: Per-instance mark-sweep/compacting object heap with strict byte-cap enforcement, weak/soft reference queues, and live RSS telemetry.
- **`zydra-interp`**: Register-based Dalvik interpreter with exception unwinding, reflection, `DexClassLoader`, and native intrinsics for Apache-2.0 AOSP `libcore` bytecode.
- **`zydra-jit`**: Tiered Cranelift (`cranelift-jit` / `cranelift-object`) ARM64 compiler promoting hot methods from interpreter to native machine code, plus install-time AOT caching.
- **`zydra-jdwp`**: Full JDWP wire protocol server integrated into VM safepoints (breakpoints, single-step, stack/frame inspection, variable eval) + **Runtime Instrumentation** (virtual `su`/privileged toggle, automatic SSL pinning bypass hook when MITM proxy is enabled, Frida-lite method trace/replace hooks).

### 3.3 ARM64 Native Code Layer (`.so` / NDK)
- **`zydra-elf`**: Parses and maps `ET_DYN` ARM64 ELF64 shared objects (`goblin`), applies `R_AARCH64_*` relocations, manages ELF TLS & `dlopen`/`dlsym` symbol tables, and activates `com.apple.security.custom-x18-abi-toggle` on macOS 26.4+.
- **`zydra-bionic`**: Implements Android Bionic ABI shims (`libc`, `libm`, `libdl`, `liblog`, `libz`, `libandroid`), Linux syscall translation into `VirtualFs` / `NetworkRouter`, and complete `JNIEnv`/`JavaVM` C-ABI tables bridging `.so` libraries directly to `zydra-interp`/`zydra-gc`.
- **`zydra-shims`**: Pure-Rust high-speed native Android shims (`rusqlite` SQLite, `rustls`/`ring` crypto, `flate2` zlib, audio stub) to bypass slow generic NDK paths where safe.

### 3.4 Android 14 (API 34) Framework
- **`zydra-fw-core`**: `Activity` lifecycle state machine, `Intent` resolver, `Context`, `PackageManager`, `SharedPreferences`, `Looper`/`Handler`, `Bundle`, local `Binder`-lite, SQLite database adapter, `Build` & system properties.
- **`zydra-fw-ui`**: View hierarchy (`View`, `ViewGroup`, `LinearLayout`, `FrameLayout`, `RelativeLayout`, `TextView`, `Button`, `EditText`, `ImageView`, `ScrollView`, `RecyclerView`), `MotionEvent`/`KeyEvent` dispatch, `Canvas`/`Paint`/`Path`/`Bitmap`/`Matrix`/`Typeface`, and real-time `uiautomator` XML hierarchy dumper.
- **`zydra-fw-web`**: `android.webkit.WebView` native bridge to macOS `WKWebView` (`objc2-web-kit`) with per-instance non-persistent/jailed `WKWebsiteDataStore`, JavaScript interface bridge, and offscreen snapshot capture.
- **`zydra-fw-gms`**: Clean-room GMS/microG compatibility stubs (FusedLocationProvider backed by `zydra-device` GPS, Firebase/FCM mock inbox, Google Sign-In/AccountManager stubs, Play Integrity/SafetyNet mock response).

### 3.5 100% Pure-Rust Rendering & Media I/O
- **`zydra-render-2d`**: `vello` + `wgpu` (Metal backend) + `cosmic-text` 2D Canvas engine rendering to shared `IOSurface` (zero-copy Metal texture into GPUI) with **lazy/on-demand rendering** when headless or minimized so background fleet instances consume ~0 GPU memory.
- **`zydra-render-gles`**: Pure-Rust OpenGL ES 2/3 & EGL shim compiling GLSL ES → WGSL via `naga` onto `wgpu` Metal.
- **`zydra-media`**: PNG screenshot encoder (`image`/`png`), MP4 recording pipeline, macOS webcam virtual camera bridge, and 2-way Mac ↔ Instance clipboard synchronization.

### 3.6 3-Layer Security Sandbox, Storage & Networking
- **`zydra-sandbox`**: Compiles and enforces per-instance macOS **Seatbelt SBPL** profiles before any APK/ELF loads (blocks `~/Desktop`, `~/Documents`, `~/.ssh`, Keychain, other instances' directories), applies `rlimit` memory/fd guards, and feeds `RamBudget` telemetry to `zydrad`.
- **`zydra-vfs`**: Strict canonical path-jailing virtual filesystem (`/data`, `/sdcard`, `/proc`, `/system/build.prop`) + APFS CoW `clonefile(2)` snapshot/restore/clone.
- **`zydra-net`**: Per-instance socket router supporting HTTP/HTTPS/SOCKS5 upstream proxies, dynamic per-instance MITM root CA + TLS interception ring buffer, bandwidth/latency throttling, and offline mode — zero macOS root or NetworkExtension required.
- **`zydra-device`**: Device fingerprint profiles (`Build.*`, `ANDROID_ID`, locale, timezone), GPS coordinate + GPX/KML route playback, battery & accelerometer/gyroscope sensor simulation.

### 3.7 Control Plane: Daemon, ADB/JDWP, REST/WS, MCP & CLI
- **`zydra-daemon` (`zydrad`)**: Single per-user supervisor daemon over Unix socket `~/.zydra/daemon.sock` (JSON-RPC 2.0, newline-delimited). Owns worker process lifecycles, per-instance single-writer locks, RAM budget enforcement, APFS snapshot/clone operations, and **AI Agent Pool Leases** (auto-reclaimed ephemeral cloned instances).
- **`zydra-adb`**: Full virtual `adbd` TCP protocol per instance (`127.0.0.1:5555+`) **plus** optional standalone `:5037` ADB host server mode. Supports `devices`, `sync:` (`push`/`pull`), `install`/`uninstall`, `screencap`, `logcat`, `forward`/`reverse`, virtual Android shell (`am`, `pm`, `input`, `uiautomator dump`, `getprop`/`setprop`, `dumpsys`, `ls`/`cat`/`rm`/`ps`/`settings`), and **JDWP forwarding** to `zydra-jdwp`.
- **`zydra-api`**: Embedded Axum HTTP/WebSocket server (default `127.0.0.1:7777`, optional Bearer token) exposing full REST CRUD, WebSocket live frame/input/logcat/HTTP-inspector streams, and Streamable HTTP MCP mount.
- **`zydra-mcp`**: Model Context Protocol server exposed over both **stdio** (`zydra mcp`) and **Streamable HTTP** (`/mcp` on `zydra-api`), providing full device lifecycle, pool leasing, screenshots, UI tree inspection, tap/swipe/type, APK install, logcat, proxy/GPS/sensor control, and runtime hook tools.

### 3.8 Desktop App (`zydra-desktop` — Rust + GPUI + `gpui-component`)
Strictly implements [DESIGN.md](DESIGN.md):
- **Tokens (`zydra-theme`)**: Warm cream editorial monochrome light mode — Paper `#ffffff`, Cream `#f9f8f6`, Sand `#f2ede5`, Jet Ink `#0a0a0a` pill CTAs (`9999px`), Dove `#d5d9e2` 1px hairline rings (zero stacked shadows), Charcoal `#151515` terminal panels with traffic-light dots (`#ff5f57`, `#ffbd2e`, `#28c840`), `universalSans`/`Inter` + `GeistMono`.
- **Top-Bar Editorial Layout (no heavy sidebar)**:
  - **Live Fleet Grid (`zydra-ui-fleet`)**: 10–20 flat Cream (`#f9f8f6`, `16px` radius) live instance cards with `IOSurface` preview, RAM/CPU telemetry, drag-and-drop `.apk`/`.apks`/`.xapk`/`.apkm`, batch Start/Stop/Clone/Headless actions, New Instance modal.
  - **Focus Player & Widgets Drawer (`zydra-ui-player`)**: Interactive screen + pop-out window + Cream widgets (Proxy/Network, GPS Map, Sensors, Device Identity, Snapshots, UI Hierarchy Tree, Runtime Hooks) + Charcoal `#151515` `GeistMono` Logcat / ADB / HTTP Inspector terminal.

---

## 4. Internal Worker IPC & Data Flow

```
  GPUI Desktop ──┐
  CLI (zydra)  ──┼──► Unix Socket JSON-RPC ──► zydrad (zydra-daemon)
  MCP (stdio)  ──┤                                  │
  REST/WS/MCP  ──┤                                  ├──► zydra-adb (:5037 / :5555+)
  ADB Clients  ──┘                                  │
                                                    ▼ (spawns 1..20 isolated workers)
                                       ┌─────────────────────────────┐
                                       │ zydra-worker (Seatbelt SBPL)│
                                       │  DEX VM + Cranelift + GC    │
                                       │  ARM64 ELF + Bionic + VFS   │
                                       │  Android 14 FW + WKWebView  │
                                       │  Vello/wgpu ──► IOSurface   │
                                       │  JDWP + Hooks + Net Proxy   │
                                       └─────────────────────────────┘
```

<div align="center">
  <img src="assets/logo/zydra-app-icon.svg" alt="Zydra" width="96" height="96" />
  <h1>Zydra</h1>
  <p>
    <strong>VM-free native Android 14 (API 34) application runtime &amp; multi-instance fleet control plane for Apple Silicon Macs — built in Rust + GPUI.</strong>
  </p>
  <p>
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-Apache--2.0-E8613C?style=flat-square" alt="License: Apache-2.0" /></a>
    <img src="https://img.shields.io/badge/Platform-macOS%20Apple%20Silicon%20(arm64)-1C1C1C?style=flat-square&logo=apple&logoColor=white" alt="macOS Apple Silicon" />
    <img src="https://img.shields.io/badge/Android-14%20(API%2034)-34A853?style=flat-square&logo=android&logoColor=white" alt="Android 14 API 34" />
    <img src="https://img.shields.io/badge/Built%20with-Rust%20%2B%20GPUI-DEA584?style=flat-square&logo=rust&logoColor=black" alt="Rust + GPUI" />
    <img src="https://img.shields.io/badge/AI%20Agents-MCP%20Server%20(22%20Tools)-2563EB?style=flat-square" alt="MCP Server" />
  </p>
  <p>
    <a href="#screenshots">Screenshots</a> ·
    <a href="#why-zydra">Why Zydra</a> ·
    <a href="#architecture">Architecture</a> ·
    <a href="#features">Features</a> ·
    <a href="#quick-start">Quick Start</a> ·
    <a href="#cli-rest-api--mcp">CLI, API &amp; MCP</a> ·
    <a href="#license--attributions">License</a>
  </p>
</div>

<p align="center">
  <img src="docs/screenshots/fleet-dark-grid.png" alt="Zydra Live Fleet Grid — Dark Mode" width="100%" />
</p>

> **No Docker. No QEMU. No Linux VM. No Hypervisor overhead.**  
> Zydra boots isolated Android 14 (`arm64-v8a`) app instances directly on Apple Silicon in **under 2 seconds**, fits **10–20 concurrent instances on a 16 GB Mac**, and exposes native **GPUI**, **ADB + JDWP**, **REST/WebSocket**, and **Model Context Protocol (MCP)** interfaces under **Apache-2.0**.

---

## Screenshots

### Focus Player · DevTools Inspector · Live Logcat & Virtual Hardware Keys
Interactive flicker-free double-buffered GPU stage with built-in Android 3-button navigation (`◁ Back`, `○ Home`, `▢ Recents`), side hardware key rail (`⏻ Power`, `Vol+`, `Vol−`, `Rotate`, `Keyboard`, `Screenshot`), per-instance MITM proxy & SSL pinning bypass toggles, and real-time Logcat / ADB / HTTP console.

<p align="center">
  <img src="docs/screenshots/focus-player-dark.png" alt="Zydra Focus Player with Network Inspector and Logcat Console" width="100%" />
</p>

### Warm-Alabaster Light Mode · Fleet Table & On-Screen Virtual Keyboard
Seamless Light & Dark theme synchronization (`Auto`, `Light`, `Dark`) paired with a compact Fleet Table view and a collapsible QWERTY virtual keyboard for touch-free text input and QA testing.

<table>
  <tr>
    <td width="50%">
      <img src="docs/screenshots/fleet-light-table.png" alt="Zydra Fleet Table — Light Mode" width="100%" />
      <p align="center"><sub><strong>Fleet Table View (Light Mode)</strong> — Real-time RAM bars, boot latency, ADB ports &amp; APFS CoW cloning</sub></p>
    </td>
    <td width="50%">
      <img src="docs/screenshots/focus-player-keyboard-light.png" alt="Zydra Focus Player with On-Screen Virtual Keyboard" width="100%" />
      <p align="center"><sub><strong>Focus Player + Virtual Keyboard (Light Mode)</strong> — Collapsible QWERTY keyboard &amp; hardware side keys</sub></p>
    </td>
  </tr>
</table>

### Multi-Language Settings & Built-in API / MCP Control Plane
Live 6-language UI localization (`English`, `Tiếng Việt`, `简体中文`, `日本語`, `한국어`, `Español`) and one-click integration snippets for **Claude Code MCP**, **ADB**, **cURL**, **TypeScript**, and **Python**.

<table>
  <tr>
    <td width="50%">
      <img src="docs/screenshots/settings-modal-dark.png" alt="Zydra 5-Tab Settings Modal" width="100%" />
      <p align="center"><sub><strong>Settings Modal</strong> — Language, appearance, RAM/GC budgets, Seatbelt sandbox &amp; storage management</sub></p>
    </td>
    <td width="50%">
      <img src="docs/screenshots/api-mcp-dark.png" alt="Zydra API and MCP Control Plane" width="100%" />
      <p align="center"><sub><strong>API &amp; MCP Control Plane</strong> — Live endpoints, stdio/HTTP MCP bridge &amp; ready-to-copy client snippets</sub></p>
    </td>
  </tr>
</table>

---

## Why Zydra?

Traditional Android emulators boot an entire Linux kernel and Android system image inside QEMU/HVF, consuming **2–4 GB RAM per instance** and **20–60 seconds per cold start**. Zydra runs Android applications natively in sandboxed per-instance macOS worker processes instead.

| Capability | Traditional VM Emulator | Zydra |
|---|---|---|
| **Virtualization Layer** | QEMU / Hypervisor.framework + Linux VM | **VM-free** native Apple Silicon process |
| **Memory per Instance** | 2,000 – 4,000 MB | **< 500 MB** (typically 90 – 220 MB) |
| **Cold Boot Time** | 20 – 60 s | **< 2.0 s** (direct APK Activity boot) |
| **16 GB Mac Density** | 2 – 3 devices | **10 – 20 concurrent instances** (global RAM budget guard) |
| **Instance Cloning & Snapshots** | Multi-GB disk copies | **< 50 ms** APFS Copy-on-Write (`clonefile(2)`) |
| **AI Agent Automation** | External Appium / flaky shell wrappers | **Native MCP Server** (22 tools, ephemeral pool leasing) |
| **Host Isolation** | Heavy VM boundary | **3-Layer Sandbox**: macOS Seatbelt SBPL + Virtual RootFS + per-instance network router |

---

## Architecture

Zydra separates its **daemon-first fleet control plane** (`zydrad`) from isolated, per-instance **`zydra-worker`** processes. Each worker combines an ahead-of-time **DEX-to-JVM translation & Android 14 Framework shim** (for real Jetpack Compose, Material 3, and Android View apps without a Linux VM) with **clean-room Rust execution, native ARM64 `.so` loading, and pure-Rust rendering**.

```text
  Zydra.app (Rust + GPUI) ──┐
  zydra CLI               ──┼──► Unix Socket JSON-RPC (~/.zydra/daemon.sock)
  Claude / Cursor MCP     ──┤                    │
  REST / WebSocket :7777  ──┤                    ▼
  ADB / JDWP :5037/:5555+ ──┘         zydrad (Supervisor Daemon)
                                       ├─ Global RAM Budget & Watchdog
                                       ├─ APFS CoW Snapshots & Clones
                                       ├─ Ephemeral AI Agent Pool Leases
                                       └─ Spawns 1..20 Isolated Workers
                                                     │
                                                     ▼
                              ┌────────────────────────────────────────────┐
                              │  zydra-worker (macOS Seatbelt SBPL Jail)   │
                              ├────────────────────────────────────────────┤
                              │  APK / XAPK / APKS / APKM + AXML / ARSC    │
                              │  DEX-to-JVM (dex2jvm) + Android 14 Shim    │
                              │  Clean-Room Rust DEX VM + Cranelift JIT    │
                              │  ARM64 ELF Loader + Bionic Libc + JNI      │
                              │  Pure-Rust 2D/GLES (wgpu Metal / naga)     │
                              │  WKWebView Bridge + GMS / microG Stubs     │
                              │  Per-Instance MITM Proxy · GPS · JDWP/Hooks│
                              └────────────────────────────────────────────┘
```

For deep implementation details, see [`ARCHITECTURE.md`](ARCHITECTURE.md), [`DESIGN.md`](DESIGN.md), and [`WORKSPACE_MAP.md`](WORKSPACE_MAP.md).

---

## Features

### Native macOS GPUI Studio (`Zydra.app`)
- **Zero-Flicker Display Pipeline**: Double-buffered `Arc<RenderImage>` GPU texture swaps with frame-hash deduplication and low idle CPU (`< 1%`).
- **Editorial Monochrome UI**: Warm-Obsidian Dark & Warm-Alabaster Light themes, Command Palette (`⌘K`), drag-and-drop `.apk`/`.apks`/`.xapk`/`.apkm` installation, and pop-out player windows.
- **Built-in Virtual Device Controls**: Android 3-button navigation bar (`◁ Back`, `○ Home`, `▢ Recents`), side hardware rail (`⏻ Power`, `Vol+`, `Vol−`, `Rotate`, `Keyboard`, `Screenshot`), and collapsible on-screen QWERTY keyboard.
- **6-Language Localization**: Live runtime switching between `English`, `Tiếng Việt`, `简体中文`, `日本語`, `한국어`, and `Español` (`Auto` detects macOS locale).

### Full DevTools & Security Instrumentation
- **Per-Instance Network Router & MITM**: Route each device independently through `Direct`, `HTTP`, `HTTPS`, or `SOCKS5` upstream proxies, inject a dynamic per-instance MITM root CA, toggle **SSL Pinning Bypass**, or simulate offline / synthetic latency (`40ms`–`800ms`) — no macOS root or NetworkExtension required.
- **Virtual Location & Identity**: Real-time GPS coordinate spoofing, GPX/KML route playback, accelerometer/gyroscope/battery simulation, and full `Build.*` / `ANDROID_ID` / locale / timezone fingerprinting.
- **Instant APFS CoW Snapshots**: Snapshot and restore clean device states in milliseconds using macOS `clonefile(2)`.
- **Live Debugging**: Embedded **JDWP** debugger bridge, runtime DEX method hooks (trace/replace/return override), live `uiautomator` XML hierarchy inspector, and multi-tab **Logcat / ADB Shell / HTTP** console.

### AI Agent Control Plane (MCP + Pool Leasing)
- **Dual-Transport MCP Server**: Run over **stdio** (`zydra mcp`) for Claude Code / Cursor or **Streamable HTTP** (`http://127.0.0.1:7777/mcp`).
- **Ephemeral Pool Leases**: Agents can acquire TTL-bounded APFS clones from a golden instance (`instance_lease`), run tests or workflows in headless mode, and auto-reclaim resources on release (`instance_release_lease`).
- **22 Built-in MCP Tools**: `instance_list`, `instance_create`, `instance_start`, `instance_stop`, `instance_clone`, `instance_delete`, `instance_lease`, `instance_release_lease`, `package_install`, `package_launch`, `screen_capture`, `ui_tree`, `input_tap`, `input_swipe`, `input_type`, `input_key`, `logcat`, `http_traffic`, `set_gps`, `set_network`, `add_hook`, `ram_budget`.

---

## Quick Start

### Prerequisites
- **Hardware / OS**: Apple Silicon Mac (`arm64` — M1, M2, M3, M4) running macOS.
- **Rust**: `1.89.0+` (automatically selected via [`rust-toolchain.toml`](rust-toolchain.toml)).
- **OpenJDK**: JDK `21+` ARM64 (used to compile and run the clean-room `dex2jvm` translator & Android Framework shim):
  ```bash
  brew install openjdk@21
  ```

### 1. Build the Clean-Room Runtime JARs
```bash
git clone https://github.com/zane-tv/Zydra.git
cd Zydra

# Compile Apache-2.0 dex2jvm translator & clean-room Android 14 Framework shim (~3s)
./runtime/dex2jvm/build.sh
./runtime/android-framework/build.sh
```

### 2. Run the Test Suite
```bash
cargo test --workspace
```

### 3. Launch the Native Desktop App (`Zydra.app`)
```bash
# Run directly in dev mode (automatically starts the embedded zydrad control plane)
cargo run --bin zydra-desktop

# Or package a signed macOS Zydra.app bundle in target/dist/Zydra.app
cargo run -p xtask -- bundle-app
open target/dist/Zydra.app
```

---

## CLI, REST API & MCP

### Unified CLI (`zydra`)
```bash
# Start the background supervisor daemon (Unix socket + REST/WS :7777 + ADB :5037 + MCP /mcp)
cargo run --bin zydrad

# Create an instance, install an APK, and boot directly into the app in < 2s
zydra instance create pixel-qa --preset pixel_8
zydra package install pixel-qa /path/to/app.apk
zydra instance start pixel-qa --package com.example.app

# Inspect UI tree, capture a screenshot, or snapshot with APFS CoW
zydra ui dump pixel-qa
zydra screen capture pixel-qa --out screen.png
zydra snapshot create pixel-qa clean-login

# Connect standard Android SDK adb directly
adb connect 127.0.0.1:5555
adb -s 127.0.0.1:5555 shell getprop ro.product.model
```

### Connect Claude Code / Cursor via MCP
```bash
# Register Zydra's stdio MCP server in Claude Code
claude mcp add zydra -- zydra mcp

# Or point any Streamable HTTP MCP client to:
# http://127.0.0.1:7777/mcp
```

### REST & WebSocket API (`127.0.0.1:7777`)
```bash
# List fleet instances
curl -s http://127.0.0.1:7777/v1/instances | jq

# Update GPS coordinates live
curl -X PUT http://127.0.0.1:7777/v1/instances/<id>/gps \
  -H "Content-Type: application/json" \
  -d '{"latitude": 37.7749, "longitude": -122.4194, "altitude_m": 15.0, "speed_mps": 0.0, "bearing_deg": 0.0, "accuracy_m": 3.0}'

# Enable MITM proxy + SSL Pinning Bypass on a single instance
curl -X PUT http://127.0.0.1:7777/v1/instances/<id>/network \
  -H "Content-Type: application/json" \
  -d '{"proxy_kind": "http", "proxy_host": "127.0.0.1", "proxy_port": 8080, "mitm_enabled": true, "ssl_pinning_bypass": true, "offline": false, "latency_ms": 0}'
```

---

## Repository Layout

| Directory | Description |
|---|---|
| `crates/core/*` | Frozen contract crates (`zydra-types`, `zydra-proto`, `zydra-abi`) |
| `crates/dex/*` | APK/XAPK/APKS/APKM unpacker, binary AXML/ARSC parser & DEX 035–041 reader |
| `crates/vm/*` | Clean-room Rust DEX interpreter, bounded GC, Cranelift ARM64 JIT/AOT, JDWP & hooks |
| `crates/native/*` | ARM64 ELF64 loader, Bionic libc shim, JNI bridge & pure-Rust native shims |
| `crates/framework/*` | Android 14 (API 34) core lifecycle, UI tree, `WKWebView` bridge & GMS/microG stubs |
| `crates/render/*` | Pure-Rust 2D/GLES renderer (`tiny-skia`, `vello`, `wgpu` Metal, `naga`, `cosmic-text`) & media |
| `crates/sys/*` | macOS Seatbelt SBPL sandbox, Virtual RootFS + APFS CoW, per-instance MITM proxy & device spoofing |
| `crates/control/*` | `zydrad` daemon, RPC client, virtual `adbd` + `:5037` bridge, Axum REST/WS API & MCP server |
| `crates/ui/*` | GPUI editorial design system (`zydra-theme`, 6-locale i18n), Fleet views & Focus Player |
| `runtime/dex2jvm` | Vendored Apache-2.0 DEX-to-JVM bytecode translator |
| `runtime/android-framework` | Clean-room Apache-2.0 Android 14 Framework JVM shim & `ZydraJvmHost` |
| `apps/*` & `xtask` | `zydra-desktop`, `zydra-worker`, `zydra-daemon-bin`, `zydra-cli`, macOS `.app` packager |

---

## License & Attributions

Zydra is licensed under the **[Apache License, Version 2.0](LICENSE)**.

- Includes [`dex2jvm`](runtime/dex2jvm/NOTICE) (Copyright 2026 kksimp, licensed under Apache-2.0; register type-inference design inspired by Google's [`enjarify`](https://github.com/google/enjarify), Apache-2.0) and the AOSP public API class hierarchy index (Copyright The Android Open Source Project, Apache-2.0).
- All showcase applications visible in [`docs/screenshots/`](docs/screenshots/) (`NovaPay`, `PulseNotes`, `GeoTrack QA`) are synthetic clean-room demo UIs generated specifically for documentation.

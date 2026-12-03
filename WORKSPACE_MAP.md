# Zydra — Multi-Agent Parallel Workspace Map

This workspace is explicitly engineered for **high-velocity parallel subagent execution** with zero file-merge conflicts and zero Cargo target-lock contention.

## 1. Parallel Coordination Rules

1. **Frozen Layer-0 Contracts:** `crates/core/zydra-types`, `crates/core/zydra-proto`, and `crates/core/zydra-abi` are created and verified in **Wave 0**. Parallel subagents in Wave 1 treat Layer-0 and root `Cargo.toml` / `Cargo.lock` as **read-only**.
2. **Strict Disjoint Ownership:** Every Wave-1 subagent owns an exclusive directory subtree under `crates/<lane>/`. No two subagents edit the same file.
3. **Zero Target-Lock Contention:** Every subagent runs Cargo with an isolated target directory:
   ```bash
   export PATH="$HOME/.cargo/bin:$PATH"
   export CARGO_TARGET_DIR="target/lanes/lane-<id>"
   cargo test -p <crate-name>
   ```
4. **Pre-Pinned Workspace Dependencies:** All external crate versions are pre-declared in root `Cargo.toml` `[workspace.dependencies]` and pre-resolved in `Cargo.lock` before Wave 1 starts, so subagents never modify root `Cargo.toml` or `Cargo.lock`.

---

## 2. Lane Ownership Matrix (Wave 1 — 8 Parallel Subagents)

| Lane | Subagent Role | Owned Directories & Crates | Depends On (Read-Only) | Verification Command |
|---|---|---|---|---|
| **A** | Package & DEX Engineer | `crates/dex/zydra-apk`<br>`crates/dex/zydra-dex` | `zydra-types` | `CARGO_TARGET_DIR=target/lanes/lane-a cargo test -p zydra-apk -p zydra-dex` |
| **B** | VM, JIT & JDWP Engineer | `crates/vm/zydra-gc`<br>`crates/vm/zydra-interp`<br>`crates/vm/zydra-jit`<br>`crates/vm/zydra-jdwp` | `zydra-types`, `zydra-proto`, `zydra-abi` | `CARGO_TARGET_DIR=target/lanes/lane-b cargo test -p zydra-gc -p zydra-interp -p zydra-jit -p zydra-jdwp` |
| **C** | ARM64 ELF & Bionic Engineer | `crates/native/zydra-elf`<br>`crates/native/zydra-bionic`<br>`crates/native/zydra-shims` | `zydra-types`, `zydra-abi` | `CARGO_TARGET_DIR=target/lanes/lane-c cargo test -p zydra-elf -p zydra-bionic -p zydra-shims` |
| **D** | Android 14 Framework Engineer | `crates/framework/zydra-fw-core`<br>`crates/framework/zydra-fw-ui`<br>`crates/framework/zydra-fw-web`<br>`crates/framework/zydra-fw-gms` | `zydra-types`, `zydra-proto`, `zydra-abi` | `CARGO_TARGET_DIR=target/lanes/lane-d cargo test -p zydra-fw-core -p zydra-fw-ui -p zydra-fw-web -p zydra-fw-gms` |
| **E** | Pure-Rust Render & Media Engineer | `crates/render/zydra-render-2d`<br>`crates/render/zydra-render-gles`<br>`crates/render/zydra-media` | `zydra-types`, `zydra-proto`, `zydra-abi` | `CARGO_TARGET_DIR=target/lanes/lane-e cargo test -p zydra-render-2d -p zydra-render-gles -p zydra-media` |
| **F** | Sandbox, VFS, Net & Device Engineer | `crates/sys/zydra-vfs`<br>`crates/sys/zydra-sandbox`<br>`crates/sys/zydra-net`<br>`crates/sys/zydra-device` | `zydra-types`, `zydra-proto`, `zydra-abi` | `CARGO_TARGET_DIR=target/lanes/lane-f cargo test -p zydra-vfs -p zydra-sandbox -p zydra-net -p zydra-device` |
| **G** | Control Plane, ADB, API & MCP Engineer | `crates/control/zydra-daemon`<br>`crates/control/zydra-client`<br>`crates/control/zydra-adb`<br>`crates/control/zydra-api`<br>`crates/control/zydra-mcp` | `zydra-types`, `zydra-proto`, `zydra-abi` | `CARGO_TARGET_DIR=target/lanes/lane-g cargo test -p zydra-daemon -p zydra-client -p zydra-adb -p zydra-api -p zydra-mcp` |
| **H** | GPUI Design System & Desktop UI Engineer | `crates/ui/zydra-theme`<br>`crates/ui/zydra-ui-fleet`<br>`crates/ui/zydra-ui-player` | `zydra-types`, `zydra-proto`, `zydra-abi`, `DESIGN.md` | `CARGO_TARGET_DIR=target/lanes/lane-h cargo test -p zydra-theme -p zydra-ui-fleet -p zydra-ui-player` |

---

## 3. Execution Waves

- **Wave 0 (Coordinator):** Create `ARCHITECTURE.md`, `WORKSPACE_MAP.md`, `LICENSE`, `rust-toolchain.toml`, `.cargo/config.toml`, root `Cargo.toml`, full Layer-0 crates (`zydra-types`, `zydra-proto`, `zydra-abi`), and crate skeletons so `Cargo.lock` resolves cleanly.
- **Wave 1 (8 Parallel Subagents):** All 8 lanes build and unit-test their crates concurrently against Layer-0 traits with zero cross-lane conflicts.
- **Wave 2 (Integration — Coordinator / 2 Parallel Subagents):** Wire `apps/zydra-worker`, `apps/zydra-daemon-bin`, `apps/zydra-cli`, `apps/zydra-desktop`, and `xtask/` (`.app` bundle with `com.apple.security.custom-x18-abi-toggle`, `.dmg`, Homebrew Cask, fleet benchmark harness).
- **Wave 3 (Verification):** Full workspace `cargo test --workspace`, end-to-end synthetic APK + DEX VM + Cranelift JIT + ELF/Bionic + VFS/Seatbelt + ADB/JDWP + REST/WS + MCP + GPUI verification and `< 500 MB` / `< 2s` budget checks.

//! macOS `.app` bundle assembly, `codesign` entitlements signing, and `.dmg` creation.

use anyhow::{bail, Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const APP_VERSION: &str = "0.1.0";
const APP_NAME: &str = "Zydra.app";

/// Locate the workspace root directory from `CARGO_MANIFEST_DIR` or current working directory.
pub fn workspace_root() -> Result<PathBuf> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    if let Some(root) = manifest_dir.parent() {
        if root.join("Cargo.toml").is_file() {
            return Ok(root.to_path_buf());
        }
    }
    let cwd = std::env::current_dir().context("read current working directory")?;
    if cwd.join("Cargo.toml").is_file() {
        return Ok(cwd);
    }
    bail!("unable to locate Zydra workspace root")
}

/// Resolve the active Cargo target directory (respecting `CARGO_TARGET_DIR`).
fn cargo_target_dir(root: &Path) -> PathBuf {
    if let Ok(custom) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(custom);
        if p.is_absolute() {
            return p;
        }
        return root.join(p);
    }
    root.join("target")
}

/// Build all 4 Zydra executables, assemble `target/dist/Zydra.app`, and ad-hoc sign with
/// `packaging/entitlements.plist` (including `com.apple.security.custom-x18-abi-toggle`).
pub fn bundle_app(release: bool) -> Result<PathBuf> {
    let root = workspace_root()?;
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());

    let mut build_cmd = Command::new(&cargo);
    build_cmd.current_dir(&root).arg("build");
    if release {
        build_cmd.arg("--release");
    }
    build_cmd.args([
        "--bin",
        "zydra-desktop",
        "--bin",
        "zydra",
        "--bin",
        "zydrad",
        "--bin",
        "zydra-worker",
    ]);

    println!(
        "[xtask] Building zydra-desktop, zydra, zydrad, zydra-worker ({})...",
        if release { "release" } else { "debug" }
    );
    let status = build_cmd
        .status()
        .context("failed to invoke cargo build for bundle-app")?;
    if !status.success() {
        bail!("cargo build failed with status {}", status);
    }

    let profile_dir = cargo_target_dir(&root).join(if release { "release" } else { "debug" });
    let dist_dir = root.join("target").join("dist");
    let app_dir = dist_dir.join(APP_NAME);
    let contents_dir = app_dir.join("Contents");
    let macos_dir = contents_dir.join("MacOS");
    let helpers_dir = contents_dir.join("Helpers");

    if app_dir.exists() {
        fs::remove_dir_all(&app_dir)
            .with_context(|| format!("clean previous {}", app_dir.display()))?;
    }
    fs::create_dir_all(&macos_dir)?;
    fs::create_dir_all(&helpers_dir)?;

    // Copy main desktop executable and helper binaries.
    let desktop_dst = macos_dir.join("zydra-desktop");
    copy_executable(&profile_dir.join("zydra-desktop"), &desktop_dst)?;

    let mut helper_destinations = Vec::new();
    for helper in ["zydra", "zydrad", "zydra-worker"] {
        let dst = helpers_dir.join(helper);
        copy_executable(&profile_dir.join(helper), &dst)?;
        helper_destinations.push(dst);
    }

    // Copy Info.plist, PkgInfo, and optional macOS Retina AppIcon.icns into Resources/.
    let info_plist_src = root.join("packaging").join("Info.plist");
    let info_plist_dst = contents_dir.join("Info.plist");
    fs::copy(&info_plist_src, &info_plist_dst).with_context(|| {
        format!(
            "copy {} -> {}",
            info_plist_src.display(),
            info_plist_dst.display()
        )
    })?;
    fs::write(contents_dir.join("PkgInfo"), b"APPL????")?;

    let resources_dir = contents_dir.join("Resources");
    fs::create_dir_all(&resources_dir)?;

    let icon_src = root.join("packaging").join("icons").join("AppIcon.icns");
    if icon_src.is_file() {
        let icon_dst = resources_dir.join("AppIcon.icns");
        fs::copy(&icon_src, &icon_dst).with_context(|| {
            format!("copy {} -> {}", icon_src.display(), icon_dst.display())
        })?;
    }

    // Bundle clean-room Apache-2.0 DEX-to-JVM runtime JARs into `Contents/Resources/runtime/`.
    let runtime_dst_dir = resources_dir.join("runtime");
    let runtime_jars = [
        (
            root.join("runtime/dex2jvm/build/dex2jvm.jar"),
            "dex2jvm.jar",
        ),
        (
            root.join("runtime/android-framework/build/zydra-android-framework.jar"),
            "zydra-android-framework.jar",
        ),
    ];
    for (src, name) in &runtime_jars {
        if src.is_file() {
            fs::create_dir_all(&runtime_dst_dir)?;
            let dst = runtime_dst_dir.join(name);
            fs::copy(src, &dst)
                .with_context(|| format!("copy {} -> {}", src.display(), dst.display()))?;
        }
    }

    // Ad-hoc codesign helpers first, then the outer .app bundle with entitlements.
    let entitlements = root.join("packaging").join("entitlements.plist");
    if !entitlements.is_file() {
        bail!("missing entitlements file at {}", entitlements.display());
    }

    #[cfg(target_os = "macos")]
    {
        for helper in &helper_destinations {
            codesign_adhoc(helper, &entitlements)?;
        }
        codesign_adhoc(&app_dir, &entitlements)?;
    }

    #[cfg(not(target_os = "macos"))]
    {
        println!("[xtask] Non-macOS host detected; skipping codesign step.");
    }

    println!("[xtask] Assembled and signed {}", app_dir.display());
    Ok(app_dir)
}

/// Run `bundle-app` and package `target/dist/Zydra-0.1.0-arm64.dmg` using `hdiutil create`.
pub fn bundle_dmg(release: bool) -> Result<PathBuf> {
    let app_dir = bundle_app(release)?;
    let root = workspace_root()?;
    let dist_dir = root.join("target").join("dist");
    let dmg_path = dist_dir.join(format!("Zydra-{}-arm64.dmg", APP_VERSION));

    let staging = tempfile::tempdir().context("create DMG staging directory")?;
    let staged_app = staging.path().join(APP_NAME);

    // Clone or recursively copy Zydra.app into the staging folder.
    let _ = zydra_vfs::clone_tree_cow(&app_dir, &staged_app)
        .map_err(|e| anyhow::anyhow!("stage Zydra.app for DMG: {}", e))?;

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/Applications", staging.path().join("Applications"))
            .context("create /Applications symlink in DMG staging dir")?;
    }

    if dmg_path.exists() {
        fs::remove_file(&dmg_path)?;
    }

    #[cfg(target_os = "macos")]
    {
        println!("[xtask] Creating {} via hdiutil...", dmg_path.display());
        let status = Command::new("hdiutil")
            .args(["create", "-volname", "Zydra", "-srcfolder"])
            .arg(staging.path())
            .args(["-ov", "-format", "UDZO"])
            .arg(&dmg_path)
            .status()
            .context("failed to run hdiutil create")?;
        if !status.success() {
            bail!("hdiutil create failed with status {}", status);
        }
        println!("[xtask] Packaged {}", dmg_path.display());
    }

    #[cfg(not(target_os = "macos"))]
    {
        bail!("hdiutil DMG creation requires macOS");
    }

    Ok(dmg_path)
}

fn copy_executable(src: &Path, dst: &Path) -> Result<()> {
    if !src.is_file() {
        bail!(
            "expected built binary at {} (not found)",
            src.display()
        );
    }
    fs::copy(src, dst)
        .with_context(|| format!("copy {} -> {}", src.display(), dst.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dst, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn codesign_adhoc(target: &Path, entitlements: &Path) -> Result<()> {
    let status = Command::new("codesign")
        .args(["--force", "--entitlements"])
        .arg(entitlements)
        .args(["--sign", "-"])
        .arg(target)
        .status()
        .with_context(|| format!("failed to execute codesign for {}", target.display()))?;
    if !status.success() {
        bail!(
            "codesign failed for {} with status {}",
            target.display(),
            status
        );
    }
    Ok(())
}

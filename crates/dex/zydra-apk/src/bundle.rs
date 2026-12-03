//! Full APK & Split APK bundle loader supporting `.apk`, `.apks`, `.xapk`, and `.apkm`.

use crate::arsc::ResourceTable;
use crate::axml::{attr_ids, AndroidManifest, AxmlDocument};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use zip::ZipArchive;
use zydra_types::{InstalledPackage, ZydraError, ZydraResult};

/// Recognized Android package container format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BundleFormat {
    Apk,
    Apks,
    Xapk,
    Apkm,
}

/// Native library ABI compatibility classification for Apple Silicon (`arm64-v8a`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum NativeAbiStatus {
    /// Package contains no native `.so` libraries (pure DEX/Java/Kotlin).
    PureJava,
    /// Package provides `lib/arm64-v8a/*.so` native libraries.
    Arm64Supported,
    /// Package ships only 32-bit ARM (`armeabi-v7a` / `armeabi`) native libraries and no `arm64-v8a`.
    Arm32Only { abis: Vec<String> },
    /// Package ships only non-ARM native libraries (e.g. `x86`, `x86_64`) and no `arm64-v8a`.
    UnsupportedAbiOnly { abis: Vec<String> },
}

/// Extracted `classes*.dex` byte buffer from an APK or split APK.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DexBlob {
    pub name: String,
    pub source_apk: String,
    pub bytes: Vec<u8>,
}

/// Extracted native shared library (`lib/<abi>/*.so`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeLibBlob {
    pub soname: String,
    pub abi: String,
    pub zip_path: String,
    pub source_apk: String,
    pub bytes: Vec<u8>,
}

/// Optional outer bundle metadata parsed from XAPK `manifest.json` or APKM `info.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundleMetadata {
    pub package_name: Option<String>,
    pub app_name: Option<String>,
    pub version_name: Option<String>,
    pub version_code: Option<i64>,
    pub declared_splits: Vec<DeclaredSplit>,
    pub declared_arches: Vec<String>,
}

/// Split APK entry listed in an outer bundle manifest (`manifest.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeclaredSplit {
    pub id: String,
    pub file: String,
}

/// Controls validation behavior when loading an APK or split bundle.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ApkLoadOptions {
    /// If true, reject APKs that contain native libraries without `arm64-v8a` (e.g. ARM32-only).
    pub require_arm64_if_native: bool,
}

impl ApkLoadOptions {
    /// Strict loading options for Apple Silicon installation (rejects ARM32-only APKs).
    pub fn strict_arm64() -> Self {
        Self {
            require_arm64_if_native: true,
        }
    }
}

/// Theme color palette extracted from an APK's `resources.arsc` (`colorPrimary`, etc.).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppThemeColors {
    pub primary: Option<u32>,
    pub primary_dark: Option<u32>,
    pub accent: Option<u32>,
    pub background: Option<u32>,
    pub surface: Option<u32>,
}

/// Fully unpacked and parsed APK or split APK bundle.
#[derive(Debug, Clone)]
pub struct ApkBundle {
    pub bundle_format: BundleFormat,
    pub manifest: AndroidManifest,
    pub resources: ResourceTable,
    pub dex_files: Vec<DexBlob>,
    pub native_libs_arm64: Vec<NativeLibBlob>,
    pub native_abis: BTreeSet<String>,
    pub abi_status: NativeAbiStatus,
    pub assets: BTreeMap<String, Vec<u8>>,
    /// Extracted binary resource files under `res/` (layouts, drawables, mipmaps, icons).
    pub res_files: BTreeMap<String, Vec<u8>>,
    pub split_apks: Vec<String>,
    pub bundle_metadata: Option<BundleMetadata>,
    pub sha256: String,
    pub size_bytes: u64,
}

impl ApkBundle {
    /// Load an `.apk`, `.apks`, `.xapk`, or `.apkm` file from disk.
    pub fn load(path: impl AsRef<Path>) -> ZydraResult<Self> {
        Self::load_with_options(path, ApkLoadOptions::default())
    }

    /// Load an `.apk`, `.apks`, `.xapk`, or `.apkm` file from disk, rejecting ARM32-only APKs.
    pub fn load_arm64(path: impl AsRef<Path>) -> ZydraResult<Self> {
        Self::load_with_options(path, ApkLoadOptions::strict_arm64())
    }

    /// Load an `.apk`, `.apks`, `.xapk`, or `.apkm` file from disk with explicit options.
    pub fn load_with_options(path: impl AsRef<Path>, opts: ApkLoadOptions) -> ZydraResult<Self> {
        let path_ref = path.as_ref();
        let bytes = std::fs::read(path_ref)?;
        let hint = path_ref.file_name().and_then(|s| s.to_str());
        Self::from_bytes_with_options(&bytes, hint, opts)
    }

    /// Parse an `.apk`, `.apks`, `.xapk`, or `.apkm` archive from an in-memory byte slice.
    pub fn from_bytes(bytes: &[u8], filename_hint: Option<&str>) -> ZydraResult<Self> {
        Self::from_bytes_with_options(bytes, filename_hint, ApkLoadOptions::default())
    }

    /// Parse an archive from bytes, rejecting ARM32-only APKs cleanly.
    pub fn from_bytes_arm64(bytes: &[u8], filename_hint: Option<&str>) -> ZydraResult<Self> {
        Self::from_bytes_with_options(bytes, filename_hint, ApkLoadOptions::strict_arm64())
    }

    /// Parse an archive from bytes with explicit `ApkLoadOptions`.
    pub fn from_bytes_with_options(
        bytes: &[u8],
        filename_hint: Option<&str>,
        opts: ApkLoadOptions,
    ) -> ZydraResult<Self> {
        let sha256 = compute_sha256_hex(bytes);
        let size_bytes = bytes.len() as u64;

        let mut archive = ZipArchive::new(Cursor::new(bytes))
            .map_err(|e| ZydraError::Format(format!("invalid ZIP/APK archive: {e}")))?;

        let mut has_root_manifest = false;
        let mut has_manifest_json = false;
        let mut has_info_json = false;
        let mut nested_apk_names: Vec<String> = Vec::new();

        for i in 0..archive.len() {
            let entry = archive
                .by_index(i)
                .map_err(|e| ZydraError::Format(format!("failed reading ZIP entry {i}: {e}")))?;
            if entry.is_dir() {
                continue;
            }
            let name = normalize_zip_path(entry.name())?;
            if is_ignored_entry(&name) {
                continue;
            }
            if name == "AndroidManifest.xml" {
                has_root_manifest = true;
            } else if name == "manifest.json" {
                has_manifest_json = true;
            } else if name == "info.json" {
                has_info_json = true;
            } else if name.to_ascii_lowercase().ends_with(".apk") {
                nested_apk_names.push(name);
            }
        }

        let bundle = if has_root_manifest {
            let parsed = parse_single_apk_archive(&mut archive, "base.apk")?;
            let mut manifest = parsed.manifest;
            manifest.resolve_resources(&parsed.resources);
            let abi_status = classify_native_abis(&parsed.native_abis);

            ApkBundle {
                bundle_format: BundleFormat::Apk,
                manifest,
                resources: parsed.resources,
                dex_files: parsed.dex_files,
                native_libs_arm64: parsed.native_libs_arm64,
                native_abis: parsed.native_abis,
                abi_status,
                assets: parsed.assets,
                res_files: parsed.res_files,
                split_apks: Vec::new(),
                bundle_metadata: None,
                sha256,
                size_bytes,
            }
        } else if !nested_apk_names.is_empty() {
            let bundle_format = detect_split_bundle_format(
                filename_hint,
                has_manifest_json,
                has_info_json,
            );
            let bundle_metadata = if has_manifest_json {
                Some(parse_xapk_manifest_json(&read_zip_entry_bytes(&mut archive, "manifest.json")?)?)
            } else if has_info_json {
                Some(parse_apkm_info_json(&read_zip_entry_bytes(&mut archive, "info.json")?)?)
            } else {
                None
            };

            nested_apk_names.sort();
            let mut parsed_apks: Vec<(String, SingleApkParts)> =
                Vec::with_capacity(nested_apk_names.len());
            for apk_name in &nested_apk_names {
                let raw_apk = read_zip_entry_bytes(&mut archive, apk_name)?;
                let mut inner = ZipArchive::new(Cursor::new(&raw_apk)).map_err(|e| {
                    ZydraError::Format(format!("invalid nested APK '{apk_name}': {e}"))
                })?;
                let parts = parse_single_apk_archive(&mut inner, apk_name)?;
                parsed_apks.push((apk_name.clone(), parts));
            }

            let base_idx = select_base_apk_index(&parsed_apks, bundle_metadata.as_ref());
            let (base_name, mut base) = parsed_apks.remove(base_idx);
            let _ = base_name;

            let mut split_apks = Vec::with_capacity(parsed_apks.len());
            for (split_name, split_parts) in parsed_apks {
                split_apks.push(split_name);
                base.resources.merge(split_parts.resources);
                base.dex_files.extend(split_parts.dex_files);
                base.native_libs_arm64.extend(split_parts.native_libs_arm64);
                base.native_abis.extend(split_parts.native_abis);
                for (k, v) in split_parts.assets {
                    base.assets.entry(k).or_insert(v);
                }
                for (k, v) in split_parts.res_files {
                    base.res_files.entry(k).or_insert(v);
                }
                for perm in split_parts.manifest.uses_permissions {
                    if !base.manifest.uses_permissions.contains(&perm) {
                        base.manifest.uses_permissions.push(perm);
                    }
                }
            }

            base.manifest.resolve_resources(&base.resources);
            if base.manifest.application.label.is_none() {
                if let Some(meta) = &bundle_metadata {
                    if let Some(name) = &meta.app_name {
                        base.manifest.application.label = Some(name.clone());
                    }
                }
            }

            let abi_status = classify_native_abis(&base.native_abis);

            ApkBundle {
                bundle_format,
                manifest: base.manifest,
                resources: base.resources,
                dex_files: base.dex_files,
                native_libs_arm64: base.native_libs_arm64,
                native_abis: base.native_abis,
                abi_status,
                assets: base.assets,
                res_files: base.res_files,
                split_apks,
                bundle_metadata,
                sha256,
                size_bytes,
            }
        } else {
            return Err(ZydraError::Format(
                "archive contains neither AndroidManifest.xml nor nested .apk splits".to_string(),
            ));
        };

        if opts.require_arm64_if_native {
            bundle.ensure_arm64_compatible()?;
        }

        Ok(bundle)
    }

    /// Return `Ok(())` if the package is pure DEX or contains `arm64-v8a` native libraries;
    /// otherwise return a clear `ZydraError::Format` rejecting ARM32-only or unsupported ABIs.
    pub fn ensure_arm64_compatible(&self) -> ZydraResult<()> {
        match &self.abi_status {
            NativeAbiStatus::PureJava | NativeAbiStatus::Arm64Supported => Ok(()),
            NativeAbiStatus::Arm32Only { abis } => Err(ZydraError::Format(format!(
                "APK '{}' contains only 32-bit ARM native libraries ({}); arm64-v8a is required",
                self.manifest.package,
                abis.join(", ")
            ))),
            NativeAbiStatus::UnsupportedAbiOnly { abis } => Err(ZydraError::Format(format!(
                "APK '{}' contains only unsupported native ABIs ({}); arm64-v8a is required",
                self.manifest.package,
                abis.join(", ")
            ))),
        }
    }

    /// Whether the bundle ships at least one `lib/arm64-v8a/*.so` library.
    pub fn has_native_arm64(&self) -> bool {
        !self.native_libs_arm64.is_empty()
    }

    /// Whether the bundle ships 32-bit ARM native libraries without `arm64-v8a`.
    pub fn is_arm32_only(&self) -> bool {
        matches!(self.abi_status, NativeAbiStatus::Arm32Only { .. })
    }

    /// Best-effort display label for the application.
    pub fn app_label(&self) -> String {
        self.manifest
            .application
            .label
            .clone()
            .or_else(|| {
                self.bundle_metadata
                    .as_ref()
                    .and_then(|m| m.app_name.clone())
            })
            .unwrap_or_else(|| self.manifest.package.clone())
    }

    /// Resolved `MAIN`/`LAUNCHER` activity class name, if declared.
    pub fn main_activity(&self) -> Option<&str> {
        self.manifest.main_activity.as_deref()
    }

    /// Parse a binary AXML resource file (such as `res/layout/activity_main.xml` or a drawable XML).
    pub fn parse_axml_res(&self, res_path: &str) -> ZydraResult<AxmlDocument> {
        let bytes = self.res_files.get(res_path).ok_or_else(|| {
            ZydraError::NotFound(format!("APK resource '{res_path}' not found"))
        })?;
        AxmlDocument::parse(bytes)
    }

    /// Enumerate available layout XML resources as `(res_id, entry_name, zip_path)`.
    pub fn layout_resources(&self) -> Vec<(u32, String, String)> {
        let mut out = Vec::new();
        let mut seen_paths = BTreeSet::new();

        for entry in self.resources.entries_by_type("layout") {
            let paths = self.resources.get_file_paths(entry.res_id);
            if let Some((_, path)) = paths
                .into_iter()
                .find(|(_, p)| self.res_files.contains_key(p))
            {
                if seen_paths.insert(path.clone()) {
                    out.push((entry.res_id, entry.entry_name.clone(), path));
                }
            }
        }

        for path in self.res_files.keys() {
            let lower = path.to_ascii_lowercase();
            if lower.starts_with("res/layout")
                && lower.ends_with(".xml")
                && seen_paths.insert(path.clone())
            {
                let stem = path
                    .rsplit('/')
                    .next()
                    .and_then(|s| s.strip_suffix(".xml"))
                    .unwrap_or("layout")
                    .to_string();
                out.push((0, stem, path.clone()));
            }
        }

        out
    }

    /// Resolve a drawable or mipmap resource ID to its highest-quality raster image `(path, bytes)`
    /// (PNG/JPEG), following `TYPE_REFERENCE` chains and `<adaptive-icon>` / `<bitmap>` / `<layer-list>`
    /// binary XML indirections cleanly.
    pub fn resolve_drawable_bytes(&self, res_id: u32) -> Option<(String, &[u8])> {
        self.resolve_drawable_bytes_depth(res_id, 0)
    }

    fn resolve_drawable_bytes_depth(&self, res_id: u32, depth: usize) -> Option<(String, &[u8])> {
        if depth > 4 || res_id == 0 {
            return None;
        }
        let candidates = self.resources.get_file_paths(res_id);

        let mut best_raster: Option<(i32, String)> = None;
        let mut xml_candidates: Vec<String> = Vec::new();

        for (density, path) in candidates {
            if !self.res_files.contains_key(&path) {
                continue;
            }
            let lower = path.to_ascii_lowercase();
            if is_raster_image_path(&lower) {
                let score = raster_candidate_score(&lower, density);
                if best_raster.as_ref().is_none_or(|(best_s, _)| score > *best_s) {
                    best_raster = Some((score, path));
                }
            } else if lower.ends_with(".xml") {
                xml_candidates.push(path);
            }
        }

        if let Some((_, best_path)) = best_raster {
            if let Some(bytes) = self.res_files.get(&best_path) {
                return Some((best_path, bytes.as_slice()));
            }
        }

        // Follow Android 8+ adaptive-icon / bitmap / layer-list / selector XML drawables.
        for xml_path in xml_candidates {
            let Ok(doc) = self.parse_axml_res(&xml_path) else {
                continue;
            };
            let refs = extract_drawable_xml_refs(&doc.root);
            for next_id in refs {
                if next_id != res_id {
                    if let Some(found) = self.resolve_drawable_bytes_depth(next_id, depth + 1) {
                        return Some(found);
                    }
                }
            }
        }

        None
    }

    /// Resolve the application's primary launcher icon raster image `(path, bytes)`, trying
    /// `AndroidManifest.xml`'s `android:icon`, common `ic_launcher` resource names, and a fallback
    /// scan of `res/mipmap*` / `res/drawable*` PNGs.
    pub fn app_icon_bytes(&self) -> Option<(String, &[u8])> {
        if let Some(icon_id) = self.manifest.application.icon_res_id {
            if let Some(found) = self.resolve_drawable_bytes(icon_id) {
                return Some(found);
            }
        }

        for (ty, name) in [
            ("mipmap", "ic_launcher"),
            ("mipmap", "ic_launcher_round"),
            ("mipmap", "ic_launcher_foreground"),
            ("mipmap", "app_icon"),
            ("drawable", "ic_launcher"),
            ("drawable", "ic_launcher_foreground"),
            ("drawable", "app_icon"),
        ] {
            if let Some(id) = self.resources.find_by_name(ty, name) {
                if let Some(found) = self.resolve_drawable_bytes(id) {
                    return Some(found);
                }
            }
        }

        let mut best: Option<(i32, String)> = None;
        for path in self.res_files.keys() {
            let lower = path.to_ascii_lowercase();
            if !is_raster_image_path(&lower) {
                continue;
            }
            if lower.contains("ic_launcher") || lower.contains("app_icon") {
                let mut score = raster_candidate_score(&lower, 0);
                if lower.contains("foreground") {
                    score += 10;
                }
                if best.as_ref().is_none_or(|(b, _)| score > *b) {
                    best = Some((score, path.clone()));
                }
            }
        }
        let (_, path) = best?;
        self.res_files.get(&path).map(|b| (path, b.as_slice()))
    }

    /// Extract brand/theme colors (`colorPrimary`, `colorAccent`, `colorBackground`, etc.) from `resources.arsc`.
    pub fn app_theme_colors(&self) -> AppThemeColors {
        let lookup = |names: &[&str]| -> Option<u32> {
            for name in names {
                if let Some(id) = self.resources.find_by_name("color", name) {
                    if let Some(c) = self.resources.get_color(id) {
                        return Some(c);
                    }
                }
            }
            None
        };
        AppThemeColors {
            primary: lookup(&[
                "colorPrimary",
                "color_primary",
                "primary",
                "md_theme_primary",
                "purple_500",
                "brand_primary",
            ]),
            primary_dark: lookup(&[
                "colorPrimaryDark",
                "color_primary_dark",
                "primary_dark",
                "purple_700",
            ]),
            accent: lookup(&[
                "colorAccent",
                "colorSecondary",
                "color_accent",
                "accent",
                "teal_200",
            ]),
            background: lookup(&[
                "colorBackground",
                "window_background",
                "background",
                "ic_launcher_background",
            ]),
            surface: lookup(&["colorSurface", "surface", "card_background"]),
        }
    }

    /// Return app-authored user-facing strings from `resources.arsc`, skipping standard AndroidX /
    /// Material / Play Services boilerplate keys.
    pub fn extract_display_strings(&self, limit: usize) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for (name, val) in self.resources.all_strings() {
            if out.len() >= limit {
                break;
            }
            if is_boilerplate_string_key(name) {
                continue;
            }
            let trimmed = val.trim();
            if trimmed.is_empty()
                || trimmed.starts_with("res/")
                || trimmed.starts_with("http://schemas.")
                || trimmed.len() > 140
            {
                continue;
            }
            out.push((name.to_string(), trimmed.to_string()));
        }
        out
    }

    /// Convert package metadata into the frozen `zydra_types::InstalledPackage` record.
    pub fn to_installed_package(&self, install_dir: PathBuf) -> InstalledPackage {
        InstalledPackage {
            package_name: self.manifest.package.clone(),
            label: self.app_label(),
            version_name: self.manifest.version_name.clone(),
            version_code: self.manifest.version_code,
            main_activity: self.manifest.main_activity.clone(),
            split_apks: self.split_apks.clone(),
            has_native_arm64: self.has_native_arm64(),
            install_dir,
            size_bytes: self.size_bytes,
            installed_at: Utc::now(),
        }
    }
}

struct SingleApkParts {
    manifest: AndroidManifest,
    resources: ResourceTable,
    dex_files: Vec<DexBlob>,
    native_libs_arm64: Vec<NativeLibBlob>,
    native_abis: BTreeSet<String>,
    assets: BTreeMap<String, Vec<u8>>,
    res_files: BTreeMap<String, Vec<u8>>,
}

const MAX_SINGLE_RES_XML_BYTES: u64 = 2 * 1024 * 1024;
const MAX_SINGLE_RES_IMAGE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_TOTAL_RES_XML_BYTES: usize = 16 * 1024 * 1024;
const MAX_TOTAL_RES_IMAGE_BYTES: usize = 24 * 1024 * 1024;

fn parse_single_apk_archive<R: Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
    source_apk: &str,
) -> ZydraResult<SingleApkParts> {
    let mut manifest_bytes: Option<Vec<u8>> = None;
    let mut arsc_bytes: Option<Vec<u8>> = None;
    let mut dex_files: Vec<DexBlob> = Vec::new();
    let mut native_libs_arm64: Vec<NativeLibBlob> = Vec::new();
    let mut native_abis: BTreeSet<String> = BTreeSet::new();
    let mut assets: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut res_files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut res_xml_total = 0usize;
    let mut res_img_total = 0usize;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| ZydraError::Format(format!("failed reading entry {i} in {source_apk}: {e}")))?;
        if entry.is_dir() {
            continue;
        }
        let name = normalize_zip_path(entry.name())?;
        if is_ignored_entry(&name) {
            continue;
        }

        if name == "AndroidManifest.xml" {
            let mut buf = Vec::with_capacity(entry.size() as usize);
            entry.read_to_end(&mut buf)?;
            manifest_bytes = Some(buf);
        } else if name == "resources.arsc" {
            let mut buf = Vec::with_capacity(entry.size() as usize);
            entry.read_to_end(&mut buf)?;
            arsc_bytes = Some(buf);
        } else if is_root_classes_dex(&name) {
            let mut buf = Vec::with_capacity(entry.size() as usize);
            entry.read_to_end(&mut buf)?;
            dex_files.push(DexBlob {
                name,
                source_apk: source_apk.to_string(),
                bytes: buf,
            });
        } else if let Some((abi, soname)) = parse_native_lib_path(&name) {
            native_abis.insert(abi.to_string());
            if abi == "arm64-v8a" {
                let mut buf = Vec::with_capacity(entry.size() as usize);
                entry.read_to_end(&mut buf)?;
                native_libs_arm64.push(NativeLibBlob {
                    soname: soname.to_string(),
                    abi: abi.to_string(),
                    zip_path: name,
                    source_apk: source_apk.to_string(),
                    bytes: buf,
                });
            }
        } else if let Some(rel_asset) = name.strip_prefix("assets/") {
            if !rel_asset.is_empty() {
                let mut buf = Vec::with_capacity(entry.size() as usize);
                entry.read_to_end(&mut buf)?;
                assets.insert(rel_asset.to_string(), buf);
            }
        } else if name.starts_with("res/") {
            let lower = name.to_ascii_lowercase();
            let entry_size = entry.size();
            if lower.ends_with(".xml")
                && entry_size <= MAX_SINGLE_RES_XML_BYTES
                && res_xml_total.saturating_add(entry_size as usize) <= MAX_TOTAL_RES_XML_BYTES
            {
                let mut buf = Vec::with_capacity(entry_size as usize);
                entry.read_to_end(&mut buf)?;
                res_xml_total += buf.len();
                res_files.insert(name, buf);
            } else if is_raster_image_path(&lower)
                && entry_size <= MAX_SINGLE_RES_IMAGE_BYTES
                && res_img_total.saturating_add(entry_size as usize) <= MAX_TOTAL_RES_IMAGE_BYTES
            {
                let mut buf = Vec::with_capacity(entry_size as usize);
                entry.read_to_end(&mut buf)?;
                res_img_total += buf.len();
                res_files.insert(name, buf);
            }
        }
    }

    let manifest_raw = manifest_bytes.ok_or_else(|| {
        ZydraError::Format(format!("APK '{source_apk}' is missing AndroidManifest.xml"))
    })?;
    let manifest = AndroidManifest::parse(&manifest_raw)?;

    let resources = if let Some(raw) = arsc_bytes {
        ResourceTable::parse(&raw)?
    } else {
        ResourceTable::default()
    };

    dex_files.sort_by(|a, b| dex_sort_key(&a.name).cmp(&dex_sort_key(&b.name)));
    native_libs_arm64.sort_by(|a, b| a.soname.cmp(&b.soname));

    Ok(SingleApkParts {
        manifest,
        resources,
        dex_files,
        native_libs_arm64,
        native_abis,
        assets,
        res_files,
    })
}

fn is_raster_image_path(lower_path: &str) -> bool {
    lower_path.ends_with(".png")
        || lower_path.ends_with(".webp")
        || lower_path.ends_with(".jpg")
        || lower_path.ends_with(".jpeg")
}

fn raster_candidate_score(lower_path: &str, config_density: u16) -> i32 {
    let mut score = if config_density > 0 && config_density < 0xFFFE {
        i32::from(config_density)
    } else if lower_path.contains("xxxhdpi") {
        640
    } else if lower_path.contains("xxhdpi") {
        480
    } else if lower_path.contains("xhdpi") {
        320
    } else if lower_path.contains("hdpi") {
        240
    } else if lower_path.contains("mdpi") {
        160
    } else if lower_path.contains("ldpi") {
        120
    } else {
        200
    };
    if lower_path.ends_with(".png") || lower_path.ends_with(".webp") {
        score += 20;
    }
    if lower_path.ends_with(".9.png") {
        score -= 100;
    }
    if lower_path.contains("mipmap") {
        score += 15;
    }
    score
}

fn extract_drawable_xml_refs(elem: &crate::axml::AxmlElement) -> Vec<u32> {
    let mut refs = Vec::new();
    // Prefer <foreground> over <background> in <adaptive-icon>, then <item>, then <bitmap>.
    let mut ordered: Vec<&crate::axml::AxmlElement> = Vec::new();
    for child in &elem.children {
        if child.name == "foreground" {
            ordered.push(child);
        }
    }
    for child in &elem.children {
        if child.name != "foreground" && child.name != "background" {
            ordered.push(child);
        }
    }
    for child in &elem.children {
        if child.name == "background" {
            ordered.push(child);
        }
    }

    if let Some(id) = elem
        .attr("drawable", Some(attr_ids::DRAWABLE))
        .or_else(|| elem.attr("src", Some(attr_ids::SRC)))
        .and_then(|a| a.as_reference())
    {
        refs.push(id);
    }

    for child in ordered {
        refs.extend(extract_drawable_xml_refs(child));
    }
    refs
}

fn is_boilerplate_string_key(key: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "abc_",
        "mtrl_",
        "m3_",
        "material_",
        "common_google_",
        "androidx_",
        "search_menu_",
        "status_bar_",
        "password_toggle_",
        "character_counter_",
        "clear_text_",
        "exposed_dropdown_",
        "fab_",
        "hide_bottom_",
        "path_password_",
        "bottom_sheet_",
        "bottomsheet_",
        "side_sheet_",
        "icon_content_description",
        "item_view_role_description",
        "nav_app_bar_",
        "call_notification_",
        "copy_toast_msg",
        "fallback_menu_",
        "fcm_",
        "gcm_",
        "google_",
        "project_id",
        "default_web_client_id",
        "firebase_",
    ];
    PREFIXES.iter().any(|p| key.starts_with(p))
}

fn classify_native_abis(abis: &BTreeSet<String>) -> NativeAbiStatus {
    if abis.is_empty() {
        return NativeAbiStatus::PureJava;
    }
    if abis.contains("arm64-v8a") {
        return NativeAbiStatus::Arm64Supported;
    }
    let abi_list: Vec<String> = abis.iter().cloned().collect();
    if abis.contains("armeabi-v7a") || abis.contains("armeabi") {
        NativeAbiStatus::Arm32Only { abis: abi_list }
    } else {
        NativeAbiStatus::UnsupportedAbiOnly { abis: abi_list }
    }
}

fn detect_split_bundle_format(
    filename_hint: Option<&str>,
    has_manifest_json: bool,
    has_info_json: bool,
) -> BundleFormat {
    if let Some(hint) = filename_hint {
        let lower = hint.to_ascii_lowercase();
        if lower.ends_with(".xapk") {
            return BundleFormat::Xapk;
        }
        if lower.ends_with(".apkm") {
            return BundleFormat::Apkm;
        }
        if lower.ends_with(".apks") {
            return BundleFormat::Apks;
        }
    }
    if has_manifest_json {
        BundleFormat::Xapk
    } else if has_info_json {
        BundleFormat::Apkm
    } else {
        BundleFormat::Apks
    }
}

fn select_base_apk_index(
    apks: &[(String, SingleApkParts)],
    meta: Option<&BundleMetadata>,
) -> usize {
    // 1. Explicit "base" entry in XAPK manifest.json.
    if let Some(m) = meta {
        if let Some(base_decl) = m.declared_splits.iter().find(|s| s.id == "base") {
            if let Some(pos) = apks
                .iter()
                .position(|(name, _)| name == &base_decl.file || name.ends_with(&format!("/{}", base_decl.file)))
            {
                return pos;
            }
        }
    }
    // 2. APK whose manifest does not declare a `split="..."` attribute (prefer base.apk / base-master.apk).
    let non_splits: Vec<usize> = apks
        .iter()
        .enumerate()
        .filter(|(_, (_, parts))| parts.manifest.split.is_none())
        .map(|(i, _)| i)
        .collect();
    if let Some(&preferred) = non_splits.iter().find(|&&i| {
        let lower = apks[i].0.to_ascii_lowercase();
        lower == "base.apk" || lower.ends_with("/base.apk") || lower.ends_with("base-master.apk")
    }) {
        return preferred;
    }
    if let Some(&first_non_split) = non_splits.first() {
        return first_non_split;
    }
    // 3. Fallback to first APK.
    0
}

fn parse_xapk_manifest_json(bytes: &[u8]) -> ZydraResult<BundleMetadata> {
    let val: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|e| ZydraError::Format(format!("invalid XAPK manifest.json: {e}")))?;

    let package_name = val
        .get("package_name")
        .and_then(|v| v.as_str())
        .map(ToString::to_string);
    let app_name = val
        .get("name")
        .and_then(|v| v.as_str())
        .map(ToString::to_string);
    let version_name = val
        .get("version_name")
        .and_then(|v| v.as_str())
        .map(ToString::to_string);
    let version_code = val.get("version_code").and_then(|v| {
        v.as_i64()
            .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
    });

    let mut declared_splits = Vec::new();
    if let Some(arr) = val.get("split_apks").and_then(|v| v.as_array()) {
        for item in arr {
            if let (Some(id), Some(file)) = (
                item.get("id").and_then(|v| v.as_str()),
                item.get("file").and_then(|v| v.as_str()),
            ) {
                declared_splits.push(DeclaredSplit {
                    id: id.to_string(),
                    file: file.to_string(),
                });
            }
        }
    }

    Ok(BundleMetadata {
        package_name,
        app_name,
        version_name,
        version_code,
        declared_splits,
        declared_arches: Vec::new(),
    })
}

fn parse_apkm_info_json(bytes: &[u8]) -> ZydraResult<BundleMetadata> {
    let val: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|e| ZydraError::Format(format!("invalid APKM info.json: {e}")))?;

    let package_name = val
        .get("pname")
        .and_then(|v| v.as_str())
        .map(ToString::to_string);
    let app_name = val
        .get("app_name")
        .and_then(|v| v.as_str())
        .map(ToString::to_string);
    let version_name = val
        .get("release_version")
        .and_then(|v| v.as_str())
        .map(ToString::to_string);
    let version_code = val.get("versioncode").and_then(|v| {
        v.as_i64()
            .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
    });
    let declared_arches = val
        .get("arches")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(ToString::to_string))
                .collect()
        })
        .unwrap_or_default();

    Ok(BundleMetadata {
        package_name,
        app_name,
        version_name,
        version_code,
        declared_splits: Vec::new(),
        declared_arches,
    })
}

fn read_zip_entry_bytes<R: Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
    target_name: &str,
) -> ZydraResult<Vec<u8>> {
    let mut entry = archive.by_name(target_name).map_err(|e| {
        ZydraError::Format(format!("failed opening ZIP entry '{target_name}': {e}"))
    })?;
    let mut buf = Vec::with_capacity(entry.size() as usize);
    entry.read_to_end(&mut buf)?;
    Ok(buf)
}

fn normalize_zip_path(raw: &str) -> ZydraResult<String> {
    let cleaned = raw.replace('\\', "/");
    if cleaned.starts_with('/') {
        return Err(ZydraError::Format(format!(
            "unsafe absolute path in ZIP archive: '{raw}'"
        )));
    }
    for comp in cleaned.split('/') {
        if comp == ".." {
            return Err(ZydraError::Format(format!(
                "unsafe path traversal entry in ZIP archive: '{raw}'"
            )));
        }
    }
    Ok(cleaned)
}

fn is_ignored_entry(name: &str) -> bool {
    name.starts_with("__MACOSX/")
        || name
            .rsplit('/')
            .next()
            .is_some_and(|base| base.starts_with("._"))
}

fn is_root_classes_dex(name: &str) -> bool {
    if name.contains('/') {
        return false;
    }
    if name == "classes.dex" {
        return true;
    }
    if let Some(rest) = name.strip_prefix("classes").and_then(|s| s.strip_suffix(".dex")) {
        !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
    } else {
        false
    }
}

fn dex_sort_key(name: &str) -> (u32, &str) {
    if name == "classes.dex" {
        return (1, name);
    }
    if let Some(num) = name
        .strip_prefix("classes")
        .and_then(|s| s.strip_suffix(".dex"))
        .and_then(|digits| digits.parse::<u32>().ok())
    {
        return (num, name);
    }
    (u32::MAX, name)
}

fn parse_native_lib_path(name: &str) -> Option<(&str, &str)> {
    let rest = name.strip_prefix("lib/")?;
    let (abi, soname) = rest.split_once('/')?;
    if !abi.is_empty() && !soname.contains('/') && soname.ends_with(".so") {
        Some((abi, soname))
    } else {
        None
    }
}

/// Compute lowercase hex SHA-256 digest of a byte slice.
pub fn compute_sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    hex::encode(digest)
}

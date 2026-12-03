//! Clean-room APK & Split APK (`.apk`, `.apks`, `.xapk`, `.apkm`) loader,
//! Binary Android XML (`AndroidManifest.xml`) parser, and `resources.arsc` parser.

pub mod arsc;
pub mod axml;
pub mod bundle;
pub mod chunk;
pub mod test_support;

pub use arsc::{ArscBuilder, ResourceEntry, ResourcePackageInfo, ResourceTable, ResourceValue};
pub use axml::{
    attr_ids, qualify_class_name, ActivityInfo, AndroidManifest, ApplicationInfo, AxmlAttribute,
    AxmlBuilder, AxmlDocument, AxmlElement, IntentFilter, ACTION_MAIN, ANDROID_NS_URI,
    CATEGORY_LAUNCHER,
};
pub use bundle::{
    compute_sha256_hex, ApkBundle, ApkLoadOptions, AppThemeColors, BundleFormat, BundleMetadata,
    DeclaredSplit, DexBlob, NativeAbiStatus, NativeLibBlob,
};
pub use chunk::{
    parse_hex_color, ChunkHeader, StringPool, TypedValue, COMPLEX_UNIT_DIP, COMPLEX_UNIT_IN,
    COMPLEX_UNIT_MM, COMPLEX_UNIT_PT, COMPLEX_UNIT_PX, COMPLEX_UNIT_SP,
};
pub use test_support::{
    build_minimal_test_apk, build_test_apk, build_test_apk_with_arsc, build_test_apkm,
    build_test_apks, build_test_split_apk, build_test_xapk, minimal_valid_dex_035, TestApkSpec,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::{
        RES_TABLE_PACKAGE_TYPE, RES_TABLE_TYPE, RES_TABLE_TYPE_TYPE, TYPE_STRING,
    };
    use std::io::{Cursor, Write};
    use std::path::PathBuf;
    use tempfile::NamedTempFile;
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    #[test]
    fn axml_parses_utf8_and_utf16_manifests_with_full_metadata() {
        for use_utf16 in [false, true] {
            let mut spec = TestApkSpec::minimal(
                "com.zydra.sample",
                "Zydra Sample App — Xin chào",
                ".ui.MainActivity",
            );
            spec.use_utf16 = use_utf16;
            spec.label_via_arsc = false;
            spec.application_name = Some(".ZydraApplication".to_string());
            spec.version_code = (2i64 << 32) | 42;
            spec.version_name = "2.4.2-beta".to_string();
            spec.min_sdk_version = 26;
            spec.target_sdk_version = 34;
            spec.permissions = vec![
                "android.permission.INTERNET".to_string(),
                "android.permission.ACCESS_NETWORK_STATE".to_string(),
            ];
            spec.extra_activities = vec![
                "SettingsActivity".to_string(),
                "com.external.AuthActivity".to_string(),
            ];

            let apk_bytes = build_test_apk(&spec).unwrap();
            let bundle = ApkBundle::from_bytes(&apk_bytes, Some("sample.apk")).unwrap();

            assert_eq!(bundle.bundle_format, BundleFormat::Apk);
            assert_eq!(bundle.manifest.package, "com.zydra.sample");
            assert_eq!(bundle.manifest.version_code, (2i64 << 32) | 42);
            assert_eq!(bundle.manifest.version_name, "2.4.2-beta");
            assert_eq!(bundle.manifest.min_sdk_version, Some(26));
            assert_eq!(bundle.manifest.target_sdk_version, Some(34));
            assert_eq!(
                bundle.manifest.uses_permissions,
                vec![
                    "android.permission.INTERNET".to_string(),
                    "android.permission.ACCESS_NETWORK_STATE".to_string(),
                ]
            );
            assert_eq!(
                bundle.manifest.application.name.as_deref(),
                Some("com.zydra.sample.ZydraApplication")
            );
            assert_eq!(
                bundle.manifest.application.label.as_deref(),
                Some("Zydra Sample App — Xin chào")
            );
            assert_eq!(
                bundle.main_activity(),
                Some("com.zydra.sample.ui.MainActivity")
            );
            assert_eq!(bundle.manifest.activities.len(), 3);
            assert_eq!(bundle.manifest.activities[0].name, "com.zydra.sample.ui.MainActivity");
            assert!(bundle.manifest.activities[0].is_launcher);
            assert_eq!(bundle.manifest.activities[0].exported, Some(true));
            assert_eq!(bundle.manifest.activities[1].name, "com.zydra.sample.SettingsActivity");
            assert!(!bundle.manifest.activities[1].is_launcher);
            assert_eq!(bundle.manifest.activities[2].name, "com.external.AuthActivity");
        }
    }

    #[test]
    fn string_pool_handles_long_utf8_and_utf16_strings() {
        let long_str = "z".repeat(300);
        let inputs = vec![
            "short".to_string(),
            long_str.clone(),
            "Tiếng Việt 🚀".to_string(),
        ];

        for utf8 in [true, false] {
            let encoded = StringPool::encode(&inputs, utf8);
            let parsed = StringPool::parse(&encoded).unwrap();
            assert_eq!(parsed.is_utf8, utf8);
            assert_eq!(parsed.strings, inputs);
        }
    }

    #[test]
    fn arsc_parser_resolves_ids_types_and_chained_references() {
        let mut builder = ArscBuilder::new("com.zydra.resdemo");
        let app_name_id = builder.add_string("app_name", "Zydra Demo");
        let greeting_id = builder.add_string("greeting", "Hello ARM64");
        let alias_id = builder.add_reference("string", "app_name_alias", app_name_id);
        let max_items_id = builder.add_integer("max_items", 256);
        let dark_mode_id = builder.add_bool("dark_mode", true);
        let accent_id = builder.add_color("accent", 0xFF00_D4FF);

        assert_eq!(app_name_id & 0xFF00_0000, 0x7f00_0000);

        let bytes = builder.build();
        let table = ResourceTable::parse(&bytes).unwrap();

        assert_eq!(table.len(), 6);
        assert_eq!(table.get_string(app_name_id), Some("Zydra Demo"));
        assert_eq!(table.get_string(greeting_id), Some("Hello ARM64"));
        assert_eq!(table.get_string(alias_id), Some("Zydra Demo"));
        assert_eq!(
            table.get_name(app_name_id).as_deref(),
            Some("com.zydra.resdemo:string/app_name")
        );
        assert_eq!(table.find_by_name("string", "greeting"), Some(greeting_id));
        assert_eq!(
            table.get(max_items_id).unwrap().value,
            ResourceValue::Simple(TypedValue::IntDec(256))
        );
        assert_eq!(
            table.get(dark_mode_id).unwrap().value,
            ResourceValue::Simple(TypedValue::Boolean(true))
        );
        assert_eq!(
            table.get(accent_id).unwrap().value,
            ResourceValue::Simple(TypedValue::ColorArgb8(0xFF00_D4FF))
        );
    }

    #[test]
    fn arsc_parser_handles_android14_compact_and_offset16_entries() {
        // Synthesize a minimal RES_TABLE_TYPE using FLAG_OFFSET16 + ENTRY_FLAG_COMPACT.
        let global_pool = StringPool::encode(&["Compact Label".to_string()], true);
        let type_pool = StringPool::encode(&["string".to_string()], true);
        let key_pool = StringPool::encode(&["compact_key".to_string()], true);

        // RES_TABLE_TYPE_TYPE: header=24, FLAG_OFFSET16=0x02, 1 entry (offset16=0 -> +2 bytes + 2 pad).
        let entries_start = 28u32;
        let mut type_chunk = Vec::new();
        type_chunk.extend_from_slice(&RES_TABLE_TYPE_TYPE.to_le_bytes());
        type_chunk.extend_from_slice(&24u16.to_le_bytes()); // header_size
        type_chunk.extend_from_slice(&(entries_start + 8).to_le_bytes()); // chunk_size
        type_chunk.push(1); // type_id = 1
        type_chunk.push(0x02); // FLAG_OFFSET16
        type_chunk.extend_from_slice(&0u16.to_le_bytes());
        type_chunk.extend_from_slice(&1u32.to_le_bytes()); // entry_count
        type_chunk.extend_from_slice(&entries_start.to_le_bytes());
        type_chunk.extend_from_slice(&4u32.to_le_bytes()); // ResTable_config.size = 4 (default)
        // Offset table (offset16 = 0, plus 2 bytes alignment pad)
        type_chunk.extend_from_slice(&0u16.to_le_bytes());
        type_chunk.extend_from_slice(&0u16.to_le_bytes());
        // Compact entry (8 bytes): key_idx=0, flags = (TYPE_STRING << 8) | 0x0008, data=0
        let compact_flags: u16 = (u16::from(TYPE_STRING) << 8) | 0x0008;
        type_chunk.extend_from_slice(&0u16.to_le_bytes());
        type_chunk.extend_from_slice(&compact_flags.to_le_bytes());
        type_chunk.extend_from_slice(&0u32.to_le_bytes());

        let pkg_hdr_size: u16 = 288;
        let type_str_off = u32::from(pkg_hdr_size);
        let key_str_off = type_str_off + type_pool.len() as u32;
        let pkg_size = (usize::from(pkg_hdr_size) + type_pool.len() + key_pool.len() + type_chunk.len()) as u32;
        let mut pkg = Vec::new();
        pkg.extend_from_slice(&RES_TABLE_PACKAGE_TYPE.to_le_bytes());
        pkg.extend_from_slice(&pkg_hdr_size.to_le_bytes());
        pkg.extend_from_slice(&pkg_size.to_le_bytes());
        pkg.extend_from_slice(&0x7fu32.to_le_bytes());
        let mut name_buf = [0u8; 256];
        for (i, u) in "com.compact.app".encode_utf16().enumerate() {
            name_buf[i * 2..i * 2 + 2].copy_from_slice(&u.to_le_bytes());
        }
        pkg.extend_from_slice(&name_buf);
        pkg.extend_from_slice(&type_str_off.to_le_bytes());
        pkg.extend_from_slice(&1u32.to_le_bytes());
        pkg.extend_from_slice(&key_str_off.to_le_bytes());
        pkg.extend_from_slice(&1u32.to_le_bytes());
        pkg.extend_from_slice(&0u32.to_le_bytes());
        pkg.extend_from_slice(&type_pool);
        pkg.extend_from_slice(&key_pool);
        pkg.extend_from_slice(&type_chunk);

        let total = (12 + global_pool.len() + pkg.len()) as u32;
        let mut arsc = Vec::new();
        arsc.extend_from_slice(&RES_TABLE_TYPE.to_le_bytes());
        arsc.extend_from_slice(&12u16.to_le_bytes());
        arsc.extend_from_slice(&total.to_le_bytes());
        arsc.extend_from_slice(&1u32.to_le_bytes());
        arsc.extend_from_slice(&global_pool);
        arsc.extend_from_slice(&pkg);

        let table = ResourceTable::parse(&arsc).unwrap();
        assert_eq!(table.get_string(0x7f01_0000), Some("Compact Label"));
        assert_eq!(
            table.get_name(0x7f01_0000).as_deref(),
            Some("com.compact.app:string/compact_key")
        );
    }

    #[test]
    fn minimal_test_apk_resolves_arsc_label_dex_assets_and_arm64_libs() {
        let mut spec = TestApkSpec::minimal("com.zydra.hello", "Hello Zydra", ".MainActivity");
        spec.dex_files = vec![
            ("classes10.dex".into(), minimal_valid_dex_035()),
            ("classes2.dex".into(), minimal_valid_dex_035()),
            ("classes.dex".into(), minimal_valid_dex_035()),
        ];
        spec.native_libs = vec![
            ("arm64-v8a".into(), "libengine.so".into(), b"\x7fELFarm64".to_vec()),
            ("armeabi-v7a".into(), "libengine.so".into(), b"\x7fELFarm32".to_vec()),
        ];
        spec.assets = vec![("www/index.html".into(), b"<h1>Zydra</h1>".to_vec())];

        let apk_bytes = build_test_apk(&spec).unwrap();
        let mut tmp = NamedTempFile::new().unwrap();
        tmp.write_all(&apk_bytes).unwrap();

        let loaded = ApkBundle::load_arm64(tmp.path()).unwrap();
        assert_eq!(loaded.manifest.package, "com.zydra.hello");
        assert_eq!(loaded.app_label(), "Hello Zydra");
        assert_eq!(loaded.manifest.application.label_res_id, Some(0x7f01_0000));
        assert_eq!(loaded.main_activity(), Some("com.zydra.hello.MainActivity"));

        // Verify natural multidex ordering: classes.dex, classes2.dex, classes10.dex.
        let dex_names: Vec<&str> = loaded.dex_files.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(dex_names, vec!["classes.dex", "classes2.dex", "classes10.dex"]);
        assert_eq!(&loaded.dex_files[0].bytes[0..8], b"dex\n035\0");

        // Verify only arm64-v8a blobs were extracted, while both ABIs are recorded.
        assert_eq!(loaded.abi_status, NativeAbiStatus::Arm64Supported);
        assert!(loaded.has_native_arm64());
        assert!(!loaded.is_arm32_only());
        assert_eq!(loaded.native_libs_arm64.len(), 1);
        assert_eq!(loaded.native_libs_arm64[0].soname, "libengine.so");
        assert_eq!(loaded.native_libs_arm64[0].bytes, b"\x7fELFarm64");
        assert!(loaded.native_abis.contains("armeabi-v7a"));

        // Verify assets and SHA-256 digest.
        assert_eq!(
            loaded.assets.get("www/index.html").map(Vec::as_slice),
            Some(b"<h1>Zydra</h1>".as_slice())
        );
        assert_eq!(loaded.sha256.len(), 64);
        assert_eq!(loaded.sha256, compute_sha256_hex(&apk_bytes));

        let installed = loaded.to_installed_package(PathBuf::from("/data/app/com.zydra.hello"));
        assert_eq!(installed.package_name, "com.zydra.hello");
        assert_eq!(installed.label, "Hello Zydra");
        assert!(installed.has_native_arm64);
    }

    #[test]
    fn arm32_only_apk_is_flagged_and_rejected_cleanly() {
        let mut spec = TestApkSpec::minimal("com.legacy.arm32", "Legacy 32", ".Main");
        spec.native_libs = vec![(
            "armeabi-v7a".into(),
            "libold.so".into(),
            b"\x7fELFlegacy32".to_vec(),
        )];
        let apk_bytes = build_test_apk(&spec).unwrap();

        // Permissive inspection flags Arm32Only cleanly.
        let inspected = ApkBundle::from_bytes(&apk_bytes, Some("legacy.apk")).unwrap();
        assert!(inspected.is_arm32_only());
        assert!(!inspected.has_native_arm64());
        assert_eq!(
            inspected.abi_status,
            NativeAbiStatus::Arm32Only {
                abis: vec!["armeabi-v7a".to_string()]
            }
        );
        assert!(inspected.ensure_arm64_compatible().is_err());

        // Strict arm64 loader rejects immediately with descriptive Format error.
        let err = ApkBundle::from_bytes_arm64(&apk_bytes, Some("legacy.apk")).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("armeabi-v7a"), "unexpected error: {msg}");
        assert!(msg.contains("arm64-v8a"), "unexpected error: {msg}");
    }

    #[test]
    fn unpacks_split_apks_xapk_and_apkm_bundles_with_arm64_splits() {
        let base_apk =
            build_minimal_test_apk("com.zydra.splitapp", "Split App", ".LaunchActivity", None)
                .unwrap();
        let arm64_split = build_test_split_apk(
            "com.zydra.splitapp",
            "config.arm64_v8a",
            &[("arm64-v8a", "libnative.so", b"\x7fELFsplit64")],
            &[("shader.wgsl", b"@fragment fn main() {}")],
        )
        .unwrap();

        // 1. Bundletool .apks
        let apks_bytes =
            build_test_apks(&base_apk, &[("base-arm64_v8a.apk", &arm64_split)]).unwrap();
        let apks = ApkBundle::from_bytes_arm64(&apks_bytes, Some("app.apks")).unwrap();
        assert_eq!(apks.bundle_format, BundleFormat::Apks);
        assert_eq!(apks.manifest.package, "com.zydra.splitapp");
        assert_eq!(apks.app_label(), "Split App");
        assert_eq!(
            apks.main_activity(),
            Some("com.zydra.splitapp.LaunchActivity")
        );
        assert_eq!(apks.split_apks, vec!["splits/base-arm64_v8a.apk"]);
        assert_eq!(apks.native_libs_arm64.len(), 1);
        assert_eq!(apks.native_libs_arm64[0].soname, "libnative.so");
        assert_eq!(
            apks.assets.get("shader.wgsl").map(Vec::as_slice),
            Some(b"@fragment fn main() {}".as_slice())
        );

        // 2. XAPK with manifest.json
        let xapk_bytes = build_test_xapk(
            "com.zydra.splitapp",
            "Split App XAPK",
            "1.0.0",
            1,
            "com.zydra.splitapp.apk",
            &base_apk,
            &[("config.arm64_v8a", "config.arm64_v8a.apk", &arm64_split)],
        )
        .unwrap();
        let xapk = ApkBundle::from_bytes_arm64(&xapk_bytes, Some("release.xapk")).unwrap();
        assert_eq!(xapk.bundle_format, BundleFormat::Xapk);
        assert_eq!(xapk.manifest.package, "com.zydra.splitapp");
        assert!(xapk.has_native_arm64());
        assert_eq!(
            xapk.bundle_metadata
                .as_ref()
                .and_then(|m| m.app_name.as_deref()),
            Some("Split App XAPK")
        );
        assert_eq!(xapk.split_apks, vec!["config.arm64_v8a.apk"]);

        // 3. APKM with info.json
        let apkm_bytes = build_test_apkm(
            "com.zydra.splitapp",
            "Split App APKM",
            "1.0.0",
            1,
            &["arm64-v8a"],
            &base_apk,
            &[("split_config.arm64_v8a.apk", &arm64_split)],
        )
        .unwrap();
        let apkm = ApkBundle::from_bytes_arm64(&apkm_bytes, Some("bundle.apkm")).unwrap();
        assert_eq!(apkm.bundle_format, BundleFormat::Apkm);
        assert!(apkm.has_native_arm64());
        assert_eq!(
            apkm.bundle_metadata
                .as_ref()
                .map(|m| m.declared_arches.clone()),
            Some(vec!["arm64-v8a".to_string()])
        );
    }

    #[test]
    fn rejects_zip_slip_traversal_entries() {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut zip = ZipWriter::new(&mut cursor);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            zip.start_file("../evil.txt", opts).unwrap();
            zip.write_all(b"pwn").unwrap();
            zip.finish().unwrap();
        }
        let err = ApkBundle::from_bytes(&cursor.into_inner(), Some("evil.apk")).unwrap_err();
        assert!(err.to_string().contains("path traversal"));
    }

    #[test]
    fn resolves_activity_alias_launcher_and_resource_id_only_attributes() {
        // Build an AXML tree using an <activity-alias> carrying MAIN/LAUNCHER + stripped attr name.
        let mut root = AxmlElement::new("manifest");
        root.attributes.push(AxmlAttribute {
            namespace: None,
            name: "package".into(),
            resource_id: None,
            raw_value: Some("com.alias.demo".into()),
            value: TypedValue::String("com.alias.demo".into()),
        });
        // Stripped attribute name "" resolved solely via RES_XML_RESOURCE_MAP_TYPE (VERSION_CODE).
        root.attributes.push(AxmlAttribute {
            namespace: Some(ANDROID_NS_URI.into()),
            name: String::new(),
            resource_id: Some(attr_ids::VERSION_CODE),
            raw_value: None,
            value: TypedValue::IntDec(77),
        });

        let mut app = AxmlElement::new("application");
        let mut real_act = AxmlElement::new("activity");
        real_act.attributes.push(AxmlAttribute {
            namespace: Some(ANDROID_NS_URI.into()),
            name: "name".into(),
            resource_id: Some(attr_ids::NAME),
            raw_value: Some(".RealMainActivity".into()),
            value: TypedValue::String(".RealMainActivity".into()),
        });
        app.children.push(real_act);

        let mut alias = AxmlElement::new("activity-alias");
        alias.attributes.push(AxmlAttribute {
            namespace: Some(ANDROID_NS_URI.into()),
            name: "name".into(),
            resource_id: Some(attr_ids::NAME),
            raw_value: Some(".LauncherAlias".into()),
            value: TypedValue::String(".LauncherAlias".into()),
        });
        alias.attributes.push(AxmlAttribute {
            namespace: Some(ANDROID_NS_URI.into()),
            name: "targetActivity".into(),
            resource_id: Some(attr_ids::TARGET_ACTIVITY),
            raw_value: Some(".RealMainActivity".into()),
            value: TypedValue::String(".RealMainActivity".into()),
        });
        let mut filter = AxmlElement::new("intent-filter");
        let mut act = AxmlElement::new("action");
        act.attributes.push(AxmlAttribute {
            namespace: Some(ANDROID_NS_URI.into()),
            name: "name".into(),
            resource_id: Some(attr_ids::NAME),
            raw_value: Some(ACTION_MAIN.into()),
            value: TypedValue::String(ACTION_MAIN.into()),
        });
        let mut cat = AxmlElement::new("category");
        cat.attributes.push(AxmlAttribute {
            namespace: Some(ANDROID_NS_URI.into()),
            name: "name".into(),
            resource_id: Some(attr_ids::NAME),
            raw_value: Some(CATEGORY_LAUNCHER.into()),
            value: TypedValue::String(CATEGORY_LAUNCHER.into()),
        });
        filter.children.push(act);
        filter.children.push(cat);
        alias.children.push(filter);
        app.children.push(alias);
        root.children.push(app);

        let axml_bytes = AxmlBuilder::new().encode(&root);
        let manifest = AndroidManifest::parse(&axml_bytes).unwrap();
        assert_eq!(manifest.package, "com.alias.demo");
        assert_eq!(manifest.version_code, 77);
        assert_eq!(
            manifest.main_activity.as_deref(),
            Some("com.alias.demo.RealMainActivity")
        );
    }

    #[test]
    fn pure_java_apk_passes_arm64_check_and_x86_only_is_rejected() {
        let pure_apk =
            build_minimal_test_apk("com.pure.dex", "Pure Java", ".Main", None).unwrap();
        let loaded = ApkBundle::from_bytes_arm64(&pure_apk, Some("pure.apk")).unwrap();
        assert_eq!(loaded.abi_status, NativeAbiStatus::PureJava);
        assert!(!loaded.has_native_arm64());
        assert!(!loaded.is_arm32_only());
        assert_eq!(loaded.dex_files.len(), 1);
        assert_eq!(loaded.dex_files[0].bytes.len(), 140);

        let mut x86_spec = TestApkSpec::minimal("com.x86.only", "X86 Only", ".Main");
        x86_spec.native_libs = vec![("x86_64".into(), "libsim.so".into(), b"\x7fELFx86".to_vec())];
        let x86_apk = build_test_apk(&x86_spec).unwrap();
        let inspected = ApkBundle::from_bytes(&x86_apk, None).unwrap();
        assert_eq!(
            inspected.abi_status,
            NativeAbiStatus::UnsupportedAbiOnly {
                abis: vec!["x86_64".to_string()]
            }
        );
        assert!(inspected.ensure_arm64_compatible().is_err());
    }

    #[test]
    fn decodes_colors_dimensions_layouts_icons_and_adaptive_icon_xml() {
        // 1. Complex dimension encode/decode roundtrip (dp/sp/px at 420dpi -> 2.625x).
        let dp16 = TypedValue::Dimension(TypedValue::encode_dimension(16.0, COMPLEX_UNIT_DIP));
        let px16 = dp16.decode_dimension_px(420).unwrap();
        assert!((px16 - 42.0).abs() < 0.05, "16dp @ 420dpi should be 42px, got {px16}");

        let sp14_5 = TypedValue::Dimension(TypedValue::encode_dimension(14.5, COMPLEX_UNIT_SP));
        let px14_5 = sp14_5.decode_dimension_px(320).unwrap();
        assert!((px14_5 - 29.0).abs() < 0.05, "14.5sp @ 320dpi should be 29px, got {px14_5}");

        assert_eq!(TypedValue::ColorRgb8(0x001A_73E8).as_color_argb(), Some(0xFF1A_73E8));
        assert_eq!(parse_hex_color("#FF8868"), Some(0xFFFF_8868));
        assert_eq!(parse_hex_color("#80123456"), Some(0x8012_3456));

        // 2. Build an APK with real binary AXML layout, icon PNG, theme colors, and strings.
        let mut layout_root = AxmlElement::new("LinearLayout");
        layout_root.attributes.push(AxmlAttribute {
            namespace: Some(ANDROID_NS_URI.into()),
            name: "orientation".into(),
            resource_id: Some(attr_ids::ORIENTATION),
            raw_value: None,
            value: TypedValue::IntDec(1),
        });
        let mut tv = AxmlElement::new("TextView");
        tv.attributes.push(AxmlAttribute {
            namespace: Some(ANDROID_NS_URI.into()),
            name: "text".into(),
            resource_id: Some(attr_ids::TEXT),
            raw_value: Some("Xin chào Zydra".into()),
            value: TypedValue::String("Xin chào Zydra".into()),
        });
        tv.attributes.push(AxmlAttribute {
            namespace: Some(ANDROID_NS_URI.into()),
            name: "textSize".into(),
            resource_id: Some(attr_ids::TEXT_SIZE),
            raw_value: None,
            value: TypedValue::Dimension(TypedValue::encode_dimension(20.0, COMPLEX_UNIT_SP)),
        });
        layout_root.children.push(tv);
        let layout_axml = AxmlBuilder::new().encode(&layout_root);

        let fake_png = b"\x89PNG\r\n\x1a\nFAKEICONBYTES".to_vec();
        let mut spec = TestApkSpec::minimal("com.zydra.uiapp", "Zydra UI App", ".MainActivity");
        spec.extra_strings = vec![("welcome_msg".into(), "Welcome Home".into())];
        spec.extra_colors = vec![
            ("colorPrimary".into(), 0xFFFF_8868),
            ("colorBackground".into(), 0xFF15_1515),
        ];
        spec.layouts = vec![("activity_main".into(), layout_axml)];
        spec.icon_png = Some(fake_png.clone());

        let apk = build_test_apk(&spec).unwrap();
        let bundle = ApkBundle::from_bytes_arm64(&apk, Some("uiapp.apk")).unwrap();

        let layouts = bundle.layout_resources();
        assert_eq!(layouts.len(), 1);
        assert_eq!(layouts[0].1, "activity_main");
        assert_eq!(layouts[0].2, "res/layout/activity_main.xml");

        let parsed_layout = bundle.parse_axml_res(&layouts[0].2).unwrap();
        assert_eq!(parsed_layout.root.name, "LinearLayout");
        assert_eq!(parsed_layout.root.children.len(), 1);
        assert_eq!(
            parsed_layout.root.children[0]
                .attr("text", Some(attr_ids::TEXT))
                .and_then(AxmlAttribute::as_str),
            Some("Xin chào Zydra")
        );

        let (icon_path, icon_bytes) = bundle.app_icon_bytes().expect("resolved app icon");
        assert_eq!(icon_path, "res/mipmap-xxhdpi/ic_launcher.png");
        assert_eq!(icon_bytes, fake_png.as_slice());

        let theme = bundle.app_theme_colors();
        assert_eq!(theme.primary, Some(0xFFFF_8868));
        assert_eq!(theme.background, Some(0xFF15_1515));
    }
}

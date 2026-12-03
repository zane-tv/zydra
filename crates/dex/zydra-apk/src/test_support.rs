//! Public helpers for synthesizing valid binary APKs, split bundles (`.apks`, `.xapk`, `.apkm`),
//! binary AXML manifests, `resources.arsc`, and minimal valid DEX 035 payloads for tests.

use crate::arsc::ArscBuilder;
use crate::axml::{
    attr_ids, AxmlAttribute, AxmlBuilder, AxmlElement, ACTION_MAIN, ANDROID_NS_URI,
    CATEGORY_LAUNCHER,
};
use crate::chunk::TypedValue;
use std::io::{Cursor, Write};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};
use zydra_types::{ZydraError, ZydraResult};

/// Specification for constructing a realistic test APK via [`build_test_apk`].
#[derive(Debug, Clone)]
pub struct TestApkSpec {
    pub package_name: String,
    pub split: Option<String>,
    pub app_label: String,
    /// When `true`, `<application android:label>` stores a `@string/app_name` reference resolved via `resources.arsc`.
    pub label_via_arsc: bool,
    pub application_name: Option<String>,
    pub version_code: i64,
    pub version_name: String,
    pub min_sdk_version: u32,
    pub target_sdk_version: u32,
    pub permissions: Vec<String>,
    pub main_activity: Option<String>,
    pub extra_activities: Vec<String>,
    /// Named DEX blobs (`("classes.dex", bytes)`). If empty and `split.is_none()`, a minimal valid DEX 035 is included.
    pub dex_files: Vec<(String, Vec<u8>)>,
    /// Native libraries `(abi, soname, elf_bytes)`, e.g. `("arm64-v8a", "libdemo.so", ...)`.
    pub native_libs: Vec<(String, String, Vec<u8>)>,
    /// Assets `(relative_path_under_assets, bytes)`, e.g. `("config.json", ...)`.
    pub assets: Vec<(String, Vec<u8>)>,
    /// Extra `string` entries added to `resources.arsc` (`(name, value)`).
    pub extra_strings: Vec<(String, String)>,
    /// Extra `color` entries added to `resources.arsc` (`(name, argb)`).
    pub extra_colors: Vec<(String, u32)>,
    /// Binary AXML layout resources `(layout_name, axml_bytes)` stored under `res/layout/<name>.xml`.
    pub layouts: Vec<(String, Vec<u8>)>,
    /// Drawable / mipmap resource files `(zip_path, bytes)` (e.g. `("res/mipmap-xxhdpi/ic_launcher.png", png)`).
    pub res_files: Vec<(String, Vec<u8>)>,
    /// Optional app icon PNG bytes wired to `<application android:icon="@mipmap/ic_launcher">`.
    pub icon_png: Option<Vec<u8>>,
    /// Use UTF-16 string pools instead of UTF-8 in AXML/ARSC.
    pub use_utf16: bool,
}

impl TestApkSpec {
    pub fn minimal(
        package_name: impl Into<String>,
        app_label: impl Into<String>,
        main_activity: impl Into<String>,
    ) -> Self {
        Self {
            package_name: package_name.into(),
            split: None,
            app_label: app_label.into(),
            label_via_arsc: true,
            application_name: None,
            version_code: 1,
            version_name: "1.0.0".to_string(),
            min_sdk_version: 24,
            target_sdk_version: 34,
            permissions: vec!["android.permission.INTERNET".to_string()],
            main_activity: Some(main_activity.into()),
            extra_activities: Vec::new(),
            dex_files: Vec::new(),
            native_libs: Vec::new(),
            assets: Vec::new(),
            extra_strings: Vec::new(),
            extra_colors: Vec::new(),
            layouts: Vec::new(),
            res_files: Vec::new(),
            icon_png: None,
            use_utf16: false,
        }
    }
}

/// Construct a valid ZIP APK with real binary AXML `AndroidManifest.xml`, `resources.arsc`,
/// and valid `classes.dex` bytes for end-to-end installation and VM integration tests.
pub fn build_minimal_test_apk(
    package_name: &str,
    app_label: &str,
    main_activity: &str,
    dex_bytes: Option<&[u8]>,
) -> ZydraResult<Vec<u8>> {
    let mut spec = TestApkSpec::minimal(package_name, app_label, main_activity);
    if let Some(dex) = dex_bytes {
        spec.dex_files.push(("classes.dex".to_string(), dex.to_vec()));
    }
    build_test_apk(&spec)
}

/// Construct a customizable valid ZIP APK from a [`TestApkSpec`].
pub fn build_test_apk(spec: &TestApkSpec) -> ZydraResult<Vec<u8>> {
    let mut arsc_builder = ArscBuilder::new(&spec.package_name);
    if spec.use_utf16 {
        arsc_builder = arsc_builder.with_utf16_pools();
    }
    let app_name_res_id = arsc_builder.add_string("app_name", &spec.app_label);
    for (k, v) in &spec.extra_strings {
        arsc_builder.add_string(k, v);
    }
    for (k, c) in &spec.extra_colors {
        arsc_builder.add_color(k, *c);
    }
    let icon_res_id = spec.icon_png.as_ref().map(|_| {
        arsc_builder.add_mipmap("ic_launcher", "res/mipmap-xxhdpi/ic_launcher.png")
    });
    for (layout_name, _) in &spec.layouts {
        arsc_builder.add_layout(layout_name, format!("res/layout/{layout_name}.xml"));
    }
    let arsc_bytes = arsc_builder.build();
    build_test_apk_with_arsc(spec, arsc_bytes, Some(app_name_res_id), icon_res_id)
}

/// Construct a valid ZIP APK using a caller-supplied prebuilt `resources.arsc` buffer and
/// explicit resource IDs for `app_name` and `ic_launcher`.
pub fn build_test_apk_with_arsc(
    spec: &TestApkSpec,
    arsc_bytes: Vec<u8>,
    app_name_res_id: Option<u32>,
    icon_res_id: Option<u32>,
) -> ZydraResult<Vec<u8>> {
    let manifest_root = build_manifest_axml_tree(spec, app_name_res_id, icon_res_id);
    let axml_builder = if spec.use_utf16 {
        AxmlBuilder::new().with_utf16_pool()
    } else {
        AxmlBuilder::new()
    };
    let manifest_bytes = axml_builder.encode(&manifest_root);

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        write_zip_file(&mut zip, "AndroidManifest.xml", &manifest_bytes, opts)?;
        if spec.split.is_none() || spec.label_via_arsc {
            write_zip_file(&mut zip, "resources.arsc", &arsc_bytes, opts)?;
        }

        if spec.dex_files.is_empty() && spec.split.is_none() {
            let default_dex = minimal_valid_dex_035();
            write_zip_file(&mut zip, "classes.dex", &default_dex, opts)?;
        } else {
            for (name, bytes) in &spec.dex_files {
                write_zip_file(&mut zip, name, bytes, opts)?;
            }
        }

        for (abi, soname, bytes) in &spec.native_libs {
            let path = format!("lib/{abi}/{soname}");
            write_zip_file(&mut zip, &path, bytes, opts)?;
        }

        for (rel_path, bytes) in &spec.assets {
            let path = format!("assets/{rel_path}");
            write_zip_file(&mut zip, &path, bytes, opts)?;
        }

        if let Some(icon_bytes) = &spec.icon_png {
            write_zip_file(
                &mut zip,
                "res/mipmap-xxhdpi/ic_launcher.png",
                icon_bytes,
                opts,
            )?;
        }
        for (layout_name, axml_bytes) in &spec.layouts {
            let path = format!("res/layout/{layout_name}.xml");
            write_zip_file(&mut zip, &path, axml_bytes, opts)?;
        }
        for (res_path, bytes) in &spec.res_files {
            write_zip_file(&mut zip, res_path, bytes, opts)?;
        }

        zip.finish()
            .map_err(|e| ZydraError::Format(format!("failed finalizing test APK zip: {e}")))?;
    }

    Ok(cursor.into_inner())
}

/// Build a config split APK (e.g. `config.arm64_v8a.apk`) containing native libraries and/or assets.
pub fn build_test_split_apk(
    package_name: &str,
    split_name: &str,
    native_libs: &[(&str, &str, &[u8])],
    assets: &[(&str, &[u8])],
) -> ZydraResult<Vec<u8>> {
    let mut spec = TestApkSpec {
        package_name: package_name.to_string(),
        split: Some(split_name.to_string()),
        app_label: String::new(),
        label_via_arsc: false,
        application_name: None,
        version_code: 1,
        version_name: "1.0.0".to_string(),
        min_sdk_version: 24,
        target_sdk_version: 34,
        permissions: Vec::new(),
        main_activity: None,
        extra_activities: Vec::new(),
        dex_files: Vec::new(),
        native_libs: native_libs
            .iter()
            .map(|(abi, so, b)| ((*abi).to_string(), (*so).to_string(), b.to_vec()))
            .collect(),
        assets: assets
            .iter()
            .map(|(p, b)| ((*p).to_string(), b.to_vec()))
            .collect(),
        extra_strings: Vec::new(),
        extra_colors: Vec::new(),
        layouts: Vec::new(),
        res_files: Vec::new(),
        icon_png: None,
        use_utf16: false,
    };
    // Split APKs generally omit <application>/<activity> launcher definitions.
    spec.permissions.clear();
    build_test_apk(&spec)
}

/// Package a base APK + split APKs into a bundletool-style `.apks` ZIP archive.
pub fn build_test_apks(base_apk: &[u8], splits: &[(&str, &[u8])]) -> ZydraResult<Vec<u8>> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        write_zip_file(&mut zip, "splits/base-master.apk", base_apk, opts)?;
        for (name, bytes) in splits {
            let entry = if name.contains('/') {
                (*name).to_string()
            } else {
                format!("splits/{name}")
            };
            write_zip_file(&mut zip, &entry, bytes, opts)?;
        }
        zip.finish()
            .map_err(|e| ZydraError::Format(format!("failed finalizing test .apks: {e}")))?;
    }
    Ok(cursor.into_inner())
}

/// Package a base APK + splits + `manifest.json` into an `.xapk` archive.
pub fn build_test_xapk(
    package_name: &str,
    app_name: &str,
    version_name: &str,
    version_code: i64,
    base_filename: &str,
    base_apk: &[u8],
    splits: &[(&str, &str, &[u8])],
) -> ZydraResult<Vec<u8>> {
    let mut split_entries = vec![serde_json::json!({
        "id": "base",
        "file": base_filename
    })];
    for (id, file, _) in splits {
        split_entries.push(serde_json::json!({
            "id": id,
            "file": file
        }));
    }
    let manifest_json = serde_json::json!({
        "xapk_version": 2,
        "package_name": package_name,
        "name": app_name,
        "version_code": version_code.to_string(),
        "version_name": version_name,
        "split_apks": split_entries
    });
    let manifest_bytes = serde_json::to_vec_pretty(&manifest_json)
        .map_err(|e| ZydraError::Format(format!("failed serializing manifest.json: {e}")))?;

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        write_zip_file(&mut zip, "manifest.json", &manifest_bytes, opts)?;
        write_zip_file(&mut zip, base_filename, base_apk, opts)?;
        for (_, file, bytes) in splits {
            write_zip_file(&mut zip, file, bytes, opts)?;
        }
        zip.finish()
            .map_err(|e| ZydraError::Format(format!("failed finalizing test .xapk: {e}")))?;
    }
    Ok(cursor.into_inner())
}

/// Package a base APK + splits + `info.json` into an `.apkm` archive.
pub fn build_test_apkm(
    package_name: &str,
    app_name: &str,
    version_name: &str,
    version_code: i64,
    arches: &[&str],
    base_apk: &[u8],
    splits: &[(&str, &[u8])],
) -> ZydraResult<Vec<u8>> {
    let info_json = serde_json::json!({
        "pname": package_name,
        "app_name": app_name,
        "release_version": version_name,
        "versioncode": version_code.to_string(),
        "arches": arches
    });
    let info_bytes = serde_json::to_vec_pretty(&info_json)
        .map_err(|e| ZydraError::Format(format!("failed serializing info.json: {e}")))?;

    let mut cursor = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        write_zip_file(&mut zip, "info.json", &info_bytes, opts)?;
        write_zip_file(&mut zip, "base.apk", base_apk, opts)?;
        for (file, bytes) in splits {
            write_zip_file(&mut zip, file, bytes, opts)?;
        }
        zip.finish()
            .map_err(|e| ZydraError::Format(format!("failed finalizing test .apkm: {e}")))?;
    }
    Ok(cursor.into_inner())
}

fn build_manifest_axml_tree(
    spec: &TestApkSpec,
    app_label_res_id: Option<u32>,
    icon_res_id: Option<u32>,
) -> AxmlElement {
    let mut root = AxmlElement::new("manifest");
    root.attributes.push(AxmlAttribute {
        namespace: None,
        name: "package".to_string(),
        resource_id: None,
        raw_value: Some(spec.package_name.clone()),
        value: TypedValue::String(spec.package_name.clone()),
    });
    if let Some(split) = &spec.split {
        root.attributes.push(AxmlAttribute {
            namespace: None,
            name: "split".to_string(),
            resource_id: None,
            raw_value: Some(split.clone()),
            value: TypedValue::String(split.clone()),
        });
    }
    root.attributes.push(android_attr(
        "versionCode",
        attr_ids::VERSION_CODE,
        TypedValue::IntDec((spec.version_code & 0xFFFF_FFFF) as i32),
    ));
    let major = (spec.version_code >> 32) as i32;
    if major != 0 {
        root.attributes.push(android_attr(
            "versionCodeMajor",
            attr_ids::VERSION_CODE_MAJOR,
            TypedValue::IntDec(major),
        ));
    }
    root.attributes.push(android_attr(
        "versionName",
        attr_ids::VERSION_NAME,
        TypedValue::String(spec.version_name.clone()),
    ));

    // <uses-sdk android:minSdkVersion="..." android:targetSdkVersion="..."/>
    let mut uses_sdk = AxmlElement::new("uses-sdk");
    uses_sdk.attributes.push(android_attr(
        "minSdkVersion",
        attr_ids::MIN_SDK_VERSION,
        TypedValue::IntDec(spec.min_sdk_version as i32),
    ));
    uses_sdk.attributes.push(android_attr(
        "targetSdkVersion",
        attr_ids::TARGET_SDK_VERSION,
        TypedValue::IntDec(spec.target_sdk_version as i32),
    ));
    root.children.push(uses_sdk);

    // <uses-permission android:name="..."/>
    for perm in &spec.permissions {
        let mut p = AxmlElement::new("uses-permission");
        p.attributes.push(android_attr(
            "name",
            attr_ids::NAME,
            TypedValue::String(perm.clone()),
        ));
        root.children.push(p);
    }

    // <application ...>
    if spec.split.is_none() {
        let mut app = AxmlElement::new("application");
        if let Some(app_name) = &spec.application_name {
            app.attributes.push(android_attr(
                "name",
                attr_ids::NAME,
                TypedValue::String(app_name.clone()),
            ));
        }
        let label_val = if spec.label_via_arsc {
            if let Some(res_id) = app_label_res_id {
                TypedValue::Reference(res_id)
            } else {
                TypedValue::String(spec.app_label.clone())
            }
        } else {
            TypedValue::String(spec.app_label.clone())
        };
        app.attributes.push(android_attr("label", attr_ids::LABEL, label_val));
        if let Some(ic_id) = icon_res_id {
            app.attributes
                .push(android_attr("icon", attr_ids::ICON, TypedValue::Reference(ic_id)));
        }

        if let Some(main_act) = &spec.main_activity {
            let mut act = AxmlElement::new("activity");
            act.attributes.push(android_attr(
                "name",
                attr_ids::NAME,
                TypedValue::String(main_act.clone()),
            ));
            act.attributes.push(android_attr(
                "exported",
                attr_ids::EXPORTED,
                TypedValue::Boolean(true),
            ));

            let mut filter = AxmlElement::new("intent-filter");
            let mut action = AxmlElement::new("action");
            action.attributes.push(android_attr(
                "name",
                attr_ids::NAME,
                TypedValue::String(ACTION_MAIN.to_string()),
            ));
            let mut cat = AxmlElement::new("category");
            cat.attributes.push(android_attr(
                "name",
                attr_ids::NAME,
                TypedValue::String(CATEGORY_LAUNCHER.to_string()),
            ));
            filter.children.push(action);
            filter.children.push(cat);
            act.children.push(filter);
            app.children.push(act);
        }

        for extra in &spec.extra_activities {
            let mut act = AxmlElement::new("activity");
            act.attributes.push(android_attr(
                "name",
                attr_ids::NAME,
                TypedValue::String(extra.clone()),
            ));
            app.children.push(act);
        }

        root.children.push(app);
    }

    root
}

fn android_attr(name: &str, res_id: u32, value: TypedValue) -> AxmlAttribute {
    let raw_value = match &value {
        TypedValue::String(s) => Some(s.clone()),
        _ => None,
    };
    AxmlAttribute {
        namespace: Some(ANDROID_NS_URI.to_string()),
        name: name.to_string(),
        resource_id: Some(res_id),
        raw_value,
        value,
    }
}

fn write_zip_file<W: Write + std::io::Seek>(
    zip: &mut ZipWriter<W>,
    name: &str,
    data: &[u8],
    options: SimpleFileOptions,
) -> ZydraResult<()> {
    zip.start_file(name, options)
        .map_err(|e| ZydraError::Format(format!("zip start_file '{name}' failed: {e}")))?;
    zip.write_all(data)?;
    Ok(())
}

/// Emit a minimal, 100% spec-compliant DEX 035 binary (with valid `map_list`, SHA-1, and Adler-32).
pub fn minimal_valid_dex_035() -> Vec<u8> {
    // 112-byte header + 28-byte map_list (4-byte count=2 + 2 * 12-byte map_items) = 140 bytes.
    let map_off: u32 = 0x70;
    let file_size: u32 = 0x70 + 28;
    let data_off: u32 = 0x70;
    let data_size: u32 = 28;

    let mut buf = vec![0u8; file_size as usize];
    buf[0..8].copy_from_slice(b"dex\n035\0");
    buf[32..36].copy_from_slice(&file_size.to_le_bytes());
    buf[36..40].copy_from_slice(&0x70u32.to_le_bytes()); // header_size
    buf[40..44].copy_from_slice(&0x1234_5678u32.to_le_bytes()); // ENDIAN_CONSTANT
    buf[52..56].copy_from_slice(&map_off.to_le_bytes());
    buf[104..108].copy_from_slice(&data_size.to_le_bytes());
    buf[108..112].copy_from_slice(&data_off.to_le_bytes());

    // map_list at 0x70: 2 entries (HEADER_ITEM + MAP_LIST).
    let m = map_off as usize;
    buf[m..m + 4].copy_from_slice(&2u32.to_le_bytes());
    // Entry 0: TYPE_HEADER_ITEM (0x0000), size=1, offset=0
    buf[m + 4..m + 6].copy_from_slice(&0x0000u16.to_le_bytes());
    buf[m + 8..m + 12].copy_from_slice(&1u32.to_le_bytes());
    buf[m + 12..m + 16].copy_from_slice(&0u32.to_le_bytes());
    // Entry 1: TYPE_MAP_LIST (0x1000), size=1, offset=0x70
    buf[m + 16..m + 18].copy_from_slice(&0x1000u16.to_le_bytes());
    buf[m + 20..m + 24].copy_from_slice(&1u32.to_le_bytes());
    buf[m + 24..m + 28].copy_from_slice(&map_off.to_le_bytes());

    let sig = dex_sha1(&buf[32..]);
    buf[12..32].copy_from_slice(&sig);
    let csum = dex_adler32(&buf[12..]);
    buf[8..12].copy_from_slice(&csum.to_le_bytes());
    buf
}

fn dex_adler32(data: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65_521;
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for chunk in data.chunks(5552) {
        for &byte in chunk {
            a += u32::from(byte);
            b += a;
        }
        a %= MOD_ADLER;
        b %= MOD_ADLER;
    }
    (b << 16) | a
}

fn dex_sha1(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 80];
    for chunk in padded.chunks_exact(64) {
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}

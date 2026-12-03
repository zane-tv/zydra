//! Dynamic synthesis of virtual Android `/proc/*` and `/system/build.prop` files.

use zydra_types::{DeviceIdentity, DEFAULT_INSTANCE_MAX_RAM_MB};

/// Virtual read-only Android paths synthesized dynamically by `JailedVirtualFs`.
pub const VIRTUAL_PROC_CPUINFO: &str = "/proc/cpuinfo";
pub const VIRTUAL_PROC_MEMINFO: &str = "/proc/meminfo";
pub const VIRTUAL_PROC_VERSION: &str = "/proc/version";
pub const VIRTUAL_SYSTEM_BUILD_PROP: &str = "/system/build.prop";

/// Returns `true` if `normalized_android_path` is a read-only synthesized virtual file.
pub fn is_virtual_readonly_path(normalized_android_path: &str) -> bool {
    matches!(
        normalized_android_path,
        VIRTUAL_PROC_CPUINFO
            | VIRTUAL_PROC_MEMINFO
            | VIRTUAL_PROC_VERSION
            | VIRTUAL_SYSTEM_BUILD_PROP
    ) || normalized_android_path.starts_with("/proc/")
}

/// Attempt to synthesize virtual file content for a normalized Android path.
pub fn synthesize_virtual_file(
    normalized_android_path: &str,
    identity: &DeviceIdentity,
    virtual_ram_mb: u64,
) -> Option<Vec<u8>> {
    match normalized_android_path {
        VIRTUAL_PROC_CPUINFO => Some(synthesize_cpuinfo(identity).into_bytes()),
        VIRTUAL_PROC_MEMINFO => Some(synthesize_meminfo(virtual_ram_mb).into_bytes()),
        VIRTUAL_PROC_VERSION => Some(synthesize_proc_version(identity).into_bytes()),
        VIRTUAL_SYSTEM_BUILD_PROP => Some(synthesize_build_prop(identity).into_bytes()),
        _ => None,
    }
}

/// Synthesize realistic ARM64 `/proc/cpuinfo` matching an Android 14 `arm64-v8a` device.
pub fn synthesize_cpuinfo(identity: &DeviceIdentity) -> String {
    let mut out = String::with_capacity(1024);
    let cores = 8u32;
    for core in 0..cores {
        out.push_str(&format!(
            "processor\t: {core}\n\
             BogoMIPS\t: 48.00\n\
             Features\t: fp asimd evtstrm aes pmull sha1 sha2 crc32 atomics fphp asimdhp cpuid asimdrdm lrcpc dcpop asimddp\n\
             CPU implementer\t: 0x41\n\
             CPU architecture: 8\n\
             CPU variant\t: 0x1\n\
             CPU part\t: 0xd40\n\
             CPU revision\t: 0\n\n"
        ));
    }
    out.push_str(&format!(
        "Hardware\t: Zydra Virtual ARM64 ({})\n\
         ABI\t\t: {}\n\
         Serial\t\t: {}\n",
        identity.device, identity.abi, identity.serial
    ));
    out
}

/// Synthesize `/proc/meminfo` reflecting the virtualized memory footprint.
pub fn synthesize_meminfo(virtual_ram_mb: u64) -> String {
    let total_mb = virtual_ram_mb.max(u64::from(DEFAULT_INSTANCE_MAX_RAM_MB));
    let total_kb = total_mb * 1024;
    let free_kb = total_kb * 45 / 100;
    let avail_kb = total_kb * 72 / 100;
    let buffers_kb = total_kb * 4 / 100;
    let cached_kb = total_kb * 23 / 100;
    let swap_total_kb = total_kb / 2;
    let swap_free_kb = swap_total_kb;

    format!(
        "MemTotal:       {total_kb:>8} kB\n\
         MemFree:        {free_kb:>8} kB\n\
         MemAvailable:   {avail_kb:>8} kB\n\
         Buffers:        {buffers_kb:>8} kB\n\
         Cached:         {cached_kb:>8} kB\n\
         SwapCached:            0 kB\n\
         SwapTotal:      {swap_total_kb:>8} kB\n\
         SwapFree:       {swap_free_kb:>8} kB\n"
    )
}

/// Synthesize `/proc/version` matching an Android 14 GKI kernel string.
pub fn synthesize_proc_version(identity: &DeviceIdentity) -> String {
    format!(
        "Linux version 6.1.75-android{}-11-zydra (zydra@apple-silicon) \
         (Android (11368308, +pgo, +bolt, +lto, +mlgo, based on r510928) clang version 18.0.0) \
         #1 SMP PREEMPT Zydra-{} ({})\n",
        identity.release, identity.build_id, identity.abi
    )
}

/// Synthesize `/system/build.prop` dynamically from `DeviceIdentity`.
pub fn synthesize_build_prop(identity: &DeviceIdentity) -> String {
    let abilist = if identity.abi == "arm64-v8a" {
        "arm64-v8a"
    } else {
        identity.abi.as_str()
    };

    format!(
        "# Zydra synthesized Android {release} build.prop\n\
         ro.build.id={build_id}\n\
         ro.build.display.id={build_id}\n\
         ro.build.version.sdk={sdk_int}\n\
         ro.build.version.release={release}\n\
         ro.build.version.codename=REL\n\
         ro.build.version.security_patch=2024-09-05\n\
         ro.build.type=user\n\
         ro.build.tags=release-keys\n\
         ro.build.fingerprint={fingerprint}\n\
         ro.product.model={model}\n\
         ro.product.manufacturer={manufacturer}\n\
         ro.product.brand={brand}\n\
         ro.product.name={product}\n\
         ro.product.device={device}\n\
         ro.product.cpu.abi={abi}\n\
         ro.product.cpu.abilist={abilist}\n\
         ro.product.cpu.abilist64={abilist}\n\
         ro.product.cpu.abilist32=\n\
         ro.serialno={serial}\n\
         ro.boot.serialno={serial}\n\
         persist.sys.locale={locale}\n\
         persist.sys.timezone={timezone}\n\
         ro.sf.lcd_density={density_dpi}\n\
         ro.zydra.android_id={android_id}\n\
         ro.zydra.screen.width={screen_width}\n\
         ro.zydra.screen.height={screen_height}\n\
         ro.debuggable=0\n\
         ro.secure=1\n",
        release = identity.release,
        build_id = identity.build_id,
        sdk_int = identity.sdk_int,
        fingerprint = identity.fingerprint,
        model = identity.model,
        manufacturer = identity.manufacturer,
        brand = identity.brand,
        product = identity.product,
        device = identity.device,
        abi = identity.abi,
        abilist = abilist,
        serial = identity.serial,
        locale = identity.locale,
        timezone = identity.timezone,
        density_dpi = identity.density_dpi,
        android_id = identity.android_id,
        screen_width = identity.screen_width,
        screen_height = identity.screen_height,
    )
}

// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.content.pm;

public class ApplicationInfo extends PackageItemInfo {
    public static final int FLAG_SYSTEM = 1 << 0;
    public static final int FLAG_DEBUGGABLE = 1 << 1;
    public static final int FLAG_HAS_CODE = 1 << 2;
    public static final int FLAG_SUPPORTS_RTL = 1 << 22;

    public int flags = FLAG_HAS_CODE | FLAG_SUPPORTS_RTL;
    public int targetSdkVersion = 34;
    public int minSdkVersion = 24;
    public int uid = 10000;
    public String processName;
    public String sourceDir;
    public String publicSourceDir;
    public String dataDir;
    public String nativeLibraryDir;
    public String className;
    public boolean enabled = true;
}

// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.content.pm;

public class PackageInfo {
    public String packageName;
    public String versionName = "1.0.0";
    public int versionCode = 1;
    public ApplicationInfo applicationInfo;
    public long firstInstallTime;
    public long lastUpdateTime;
    public String[] requestedPermissions = new String[0];

    public long getLongVersionCode() { return versionCode; }
}

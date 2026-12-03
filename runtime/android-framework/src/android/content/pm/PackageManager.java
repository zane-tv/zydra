// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.content.pm;

import android.content.ComponentName;
import android.content.Intent;
import com.zydra.runtime.ZydraRuntimeBridge;
import java.util.*;

public abstract class PackageManager {
    public static final int PERMISSION_GRANTED = 0;
    public static final int PERMISSION_DENIED = -1;
    public static final int GET_META_DATA = 0x00000080;
    public static final int MATCH_DEFAULT_ONLY = 0x00010000;

    public static class NameNotFoundException extends android.util.AndroidException {
        public NameNotFoundException() { super(); }
        public NameNotFoundException(String name) { super(name); }
    }

    public abstract PackageInfo getPackageInfo(String packageName, int flags) throws NameNotFoundException;
    public abstract ApplicationInfo getApplicationInfo(String packageName, int flags) throws NameNotFoundException;
    public abstract int checkPermission(String permName, String pkgName);
    public abstract boolean hasSystemFeature(String name);
    public boolean hasSystemFeature(String name, int version) { return hasSystemFeature(name); }
    public CharSequence getApplicationLabel(ApplicationInfo info) { return info != null ? info.packageName : ""; }
    public Intent getLaunchIntentForPackage(String packageName) { return null; }

    public static PackageManager createDefault() {
        return new PackageManager() {
            @Override
            public PackageInfo getPackageInfo(String packageName, int flags) throws NameNotFoundException {
                ZydraRuntimeBridge b = ZydraRuntimeBridge.get();
                PackageInfo pi = new PackageInfo();
                pi.packageName = packageName != null ? packageName : (b != null ? b.packageName : "com.zydra.app");
                pi.applicationInfo = getApplicationInfo(pi.packageName, flags);
                return pi;
            }

            @Override
            public ApplicationInfo getApplicationInfo(String packageName, int flags) throws NameNotFoundException {
                ZydraRuntimeBridge b = ZydraRuntimeBridge.get();
                ApplicationInfo ai = new ApplicationInfo();
                ai.packageName = packageName != null ? packageName : (b != null ? b.packageName : "com.zydra.app");
                ai.processName = ai.packageName;
                if (b != null) {
                    ai.sourceDir = b.apkFile != null ? b.apkFile.getAbsolutePath() : "";
                    ai.publicSourceDir = ai.sourceDir;
                    ai.dataDir = b.dataDir.getAbsolutePath();
                    ai.nativeLibraryDir = new java.io.File(b.dataDir, "lib/arm64").getAbsolutePath();
                }
                return ai;
            }

            @Override
            public int checkPermission(String permName, String pkgName) {
                return PERMISSION_GRANTED;
            }

            @Override
            public boolean hasSystemFeature(String name) {
                return true;
            }
        };
    }
}

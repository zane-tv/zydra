// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.os;

import com.zydra.runtime.ZydraRuntimeBridge;
import java.io.File;

public class Environment {
    public static final String MEDIA_MOUNTED = "mounted";
    public static final String DIRECTORY_MUSIC = "Music";
    public static final String DIRECTORY_PICTURES = "Pictures";
    public static final String DIRECTORY_MOVIES = "Movies";
    public static final String DIRECTORY_DOWNLOADS = "Download";
    public static final String DIRECTORY_DCIM = "DCIM";
    public static final String DIRECTORY_DOCUMENTS = "Documents";

    private static File root() {
        ZydraRuntimeBridge b = ZydraRuntimeBridge.get();
        return b != null ? b.rootfsDir : new File("/tmp/zydra-rootfs");
    }

    public static File getRootDirectory() { return new File(root(), "system"); }
    public static File getDataDirectory() { return new File(root(), "data"); }
    public static File getDownloadCacheDirectory() { return new File(root(), "cache"); }
    public static File getExternalStorageDirectory() {
        File f = new File(root(), "sdcard");
        f.mkdirs();
        return f;
    }
    public static File getExternalStoragePublicDirectory(String type) {
        File f = new File(getExternalStorageDirectory(), type != null ? type : "");
        f.mkdirs();
        return f;
    }
    public static String getExternalStorageState() { return MEDIA_MOUNTED; }
    public static String getExternalStorageState(File path) { return MEDIA_MOUNTED; }
    public static boolean isExternalStorageEmulated() { return true; }
    public static boolean isExternalStorageRemovable() { return false; }
    public static boolean isExternalStorageManager() { return true; }
}

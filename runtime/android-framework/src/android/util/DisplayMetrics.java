// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.util;

import com.zydra.runtime.ZydraRuntimeBridge;

public class DisplayMetrics {
    public static final int DENSITY_LOW = 120;
    public static final int DENSITY_MEDIUM = 160;
    public static final int DENSITY_HIGH = 240;
    public static final int DENSITY_XHIGH = 320;
    public static final int DENSITY_XXHIGH = 480;
    public static final int DENSITY_XXXHIGH = 640;
    public static final int DENSITY_420 = 420;
    public static final int DENSITY_DEFAULT = 160;

    public int widthPixels;
    public int heightPixels;
    public float density;
    public int densityDpi;
    public float scaledDensity;
    public float xdpi;
    public float ydpi;

    public DisplayMetrics() {
        setToDefaults();
    }

    public void setToDefaults() {
        ZydraRuntimeBridge b = ZydraRuntimeBridge.get();
        this.widthPixels = b != null ? b.screenWidth : 1080;
        this.heightPixels = b != null ? b.screenHeight : 2400;
        this.densityDpi = b != null ? b.densityDpi : 420;
        this.density = this.densityDpi / 160.0f;
        this.scaledDensity = this.density;
        this.xdpi = this.densityDpi;
        this.ydpi = this.densityDpi;
    }

    public void setTo(DisplayMetrics o) {
        if (o == null) return;
        this.widthPixels = o.widthPixels;
        this.heightPixels = o.heightPixels;
        this.density = o.density;
        this.densityDpi = o.densityDpi;
        this.scaledDensity = o.scaledDensity;
        this.xdpi = o.xdpi;
        this.ydpi = o.ydpi;
    }
}

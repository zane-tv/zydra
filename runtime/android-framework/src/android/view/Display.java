// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view;

import android.graphics.Point;
import android.graphics.Rect;
import android.util.DisplayMetrics;

public final class Display {
    public static final int DEFAULT_DISPLAY = 0;
    public static final int STATE_ON = 2;
    public static final Display DEFAULT = new Display();

    public int getDisplayId() { return DEFAULT_DISPLAY; }
    public int getRotation() { return Surface.ROTATION_0; }
    public float getRefreshRate() { return 60.0f; }
    public int getState() { return STATE_ON; }

    public void getMetrics(DisplayMetrics outMetrics) {
        if (outMetrics != null) outMetrics.setToDefaults();
    }

    public void getRealMetrics(DisplayMetrics outMetrics) {
        getMetrics(outMetrics);
    }

    public void getSize(Point outSize) {
        DisplayMetrics dm = new DisplayMetrics();
        if (outSize != null) outSize.set(dm.widthPixels, dm.heightPixels);
    }

    public void getRealSize(Point outSize) { getSize(outSize); }

    public void getRectSize(Rect outSize) {
        DisplayMetrics dm = new DisplayMetrics();
        if (outSize != null) outSize.set(0, 0, dm.widthPixels, dm.heightPixels);
    }
}

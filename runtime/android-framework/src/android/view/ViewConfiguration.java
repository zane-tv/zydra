// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view;

import android.content.Context;

public class ViewConfiguration {
    private final float density;

    public ViewConfiguration() { this(2.625f); }
    public ViewConfiguration(float density) { this.density = Math.max(1f, density); }

    public static ViewConfiguration get(Context context) {
        float d = (context != null && context.getResources() != null)
                ? context.getResources().getDisplayMetrics().density : 2.625f;
        return new ViewConfiguration(d);
    }

    public static int getLongPressTimeout() { return 400; }
    public static int getTapTimeout() { return 100; }
    public static int getJumpTapTimeout() { return 500; }
    public static int getDoubleTapTimeout() { return 300; }
    public static int getPressedStateDuration() { return 64; }
    public static float getScrollFriction() { return 0.015f; }

    public int getScaledTouchSlop() { return Math.round(8 * density); }
    public int getScaledPagingTouchSlop() { return Math.round(16 * density); }
    public int getScaledDoubleTapSlop() { return Math.round(100 * density); }
    public int getScaledMinimumFlingVelocity() { return Math.round(50 * density); }
    public int getScaledMaximumFlingVelocity() { return Math.round(8000 * density); }
    public int getScaledMaximumDrawingCacheSize() { return 4 * 1024 * 1024; }
    public float getScaledHorizontalScrollFactor() { return 64f * density; }
    public float getScaledVerticalScrollFactor() { return 64f * density; }
    public int getScaledHandwritingSlop() { return Math.round(2 * density); }
    public int getScaledHandwritingGestureLineMargin() { return Math.round(16 * density); }
    public boolean hasPermanentMenuKey() { return false; }
}

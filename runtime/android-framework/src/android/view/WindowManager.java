// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view;

import android.content.Context;
import android.graphics.Rect;
import android.graphics.drawable.Drawable;
import android.util.DisplayMetrics;

public interface WindowManager extends ViewManager {
    class LayoutParams extends ViewGroup.LayoutParams {
        public static final int FLAG_FULLSCREEN = 0x00000400;
        public static final int FLAG_KEEP_SCREEN_ON = 0x00000080;
        public static final int FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS = 0x80000000;
        public static final int FLAG_TRANSLUCENT_STATUS = 0x04000000;
        public static final int FLAG_TRANSLUCENT_NAVIGATION = 0x08000000;
        public static final int SOFT_INPUT_ADJUST_RESIZE = 0x10;
        public static final int SOFT_INPUT_ADJUST_PAN = 0x20;
        public static final int LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES = 1;

        public int x, y;
        public int type = 2;
        public int flags;
        public int softInputMode;
        public int gravity;
        public float alpha = 1f;
        public int format = -3;
        public int layoutInDisplayCutoutMode;
        public android.os.IBinder token;
        public CharSequence packageName;

        public LayoutParams() { super(MATCH_PARENT, MATCH_PARENT); }
        public LayoutParams(int w, int h) { super(w, h); }
        public LayoutParams(int w, int h, int type, int flags, int format) {
            super(w, h); this.type = type; this.flags = flags; this.format = format;
        }
    }

    Display getDefaultDisplay();

    default WindowMetrics getCurrentWindowMetrics() {
        DisplayMetrics dm = new DisplayMetrics();
        return new WindowMetrics(new Rect(0, 0, dm.widthPixels, dm.heightPixels), new WindowInsets());
    }

    default WindowMetrics getMaximumWindowMetrics() {
        return getCurrentWindowMetrics();
    }

    static WindowManager createDefault() {
        return new WindowManager() {
            @Override public Display getDefaultDisplay() { return Display.DEFAULT; }
            @Override public void addView(View view, ViewGroup.LayoutParams params) {
                if (view != null) view.dispatchAttachedToWindow();
            }
            @Override public void updateViewLayout(View view, ViewGroup.LayoutParams params) {
                if (view != null) view.setLayoutParams(params);
            }
            @Override public void removeView(View view) {
                if (view != null) view.dispatchDetachedFromWindow();
            }
        };
    }
}

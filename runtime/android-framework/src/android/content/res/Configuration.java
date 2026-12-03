// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.content.res;

import android.os.LocaleList;
import android.os.Parcel;
import android.os.Parcelable;
import com.zydra.runtime.ZydraRuntimeBridge;
import java.util.Locale;

public final class Configuration implements Parcelable, Comparable<Configuration> {
    public static final int ORIENTATION_UNDEFINED = 0;
    public static final int ORIENTATION_PORTRAIT = 1;
    public static final int ORIENTATION_LANDSCAPE = 2;
    public static final int UI_MODE_NIGHT_MASK = 0x30;
    public static final int UI_MODE_NIGHT_NO = 0x10;
    public static final int UI_MODE_NIGHT_YES = 0x20;
    public static final int UI_MODE_TYPE_NORMAL = 0x01;
    public static final int SCREENLAYOUT_SIZE_NORMAL = 0x02;
    public static final int SCREENLAYOUT_LAYOUTDIR_LTR = 0x40;
    public static final int FONT_WEIGHT_ADJUSTMENT_UNDEFINED = Integer.MAX_VALUE;

    public float fontScale = 1.0f;
    public int mcc;
    public int mnc;
    public Locale locale = Locale.getDefault();
    private LocaleList localeList = LocaleList.getDefault();
    public int screenLayout = SCREENLAYOUT_SIZE_NORMAL | SCREENLAYOUT_LAYOUTDIR_LTR;
    public int touchscreen = 3;
    public int keyboard = 1;
    public int keyboardHidden = 1;
    public int hardKeyboardHidden = 2;
    public int navigation = 1;
    public int navigationHidden = 1;
    public int orientation = ORIENTATION_PORTRAIT;
    public int uiMode = UI_MODE_TYPE_NORMAL | UI_MODE_NIGHT_NO;
    public int screenWidthDp = 411;
    public int screenHeightDp = 914;
    public int smallestScreenWidthDp = 411;
    public int densityDpi = 420;
    public int fontWeightAdjustment = 0;

    public Configuration() {
        setToDefaults();
    }

    public Configuration(Configuration o) {
        setTo(o);
    }

    public void setToDefaults() {
        ZydraRuntimeBridge b = ZydraRuntimeBridge.get();
        this.fontScale = 1.0f;
        this.locale = Locale.getDefault();
        this.localeList = LocaleList.getDefault();
        if (b != null) {
            this.densityDpi = b.densityDpi;
            float d = b.densityDpi / 160f;
            this.screenWidthDp = Math.max(320, Math.round(b.screenWidth / d));
            this.screenHeightDp = Math.max(480, Math.round(b.screenHeight / d));
            this.smallestScreenWidthDp = Math.min(screenWidthDp, screenHeightDp);
            this.orientation = b.screenWidth > b.screenHeight ? ORIENTATION_LANDSCAPE : ORIENTATION_PORTRAIT;
        }
    }

    public void setTo(Configuration o) {
        if (o == null) return;
        this.fontScale = o.fontScale;
        this.locale = o.locale;
        this.localeList = o.localeList;
        this.orientation = o.orientation;
        this.uiMode = o.uiMode;
        this.screenWidthDp = o.screenWidthDp;
        this.screenHeightDp = o.screenHeightDp;
        this.smallestScreenWidthDp = o.smallestScreenWidthDp;
        this.densityDpi = o.densityDpi;
        this.screenLayout = o.screenLayout;
        this.fontWeightAdjustment = o.fontWeightAdjustment;
    }

    public LocaleList getLocales() { return localeList != null ? localeList : LocaleList.getDefault(); }
    public void setLocales(LocaleList loc) {
        this.localeList = loc != null ? loc : LocaleList.getDefault();
        if (!this.localeList.isEmpty()) this.locale = this.localeList.get(0);
    }
    public void setLocale(Locale loc) {
        this.locale = loc != null ? loc : Locale.getDefault();
        this.localeList = new LocaleList(this.locale);
    }
    public int getLayoutDirection() { return 0; }
    public boolean isNightModeActive() { return (uiMode & UI_MODE_NIGHT_MASK) == UI_MODE_NIGHT_YES; }
    public int updateFrom(Configuration delta) { setTo(delta); return 0; }
    public int diff(Configuration delta) { return 0; }

    @Override public int compareTo(Configuration that) { return 0; }
    @Override public int describeContents() { return 0; }
    @Override public void writeToParcel(Parcel dest, int flags) {}
}

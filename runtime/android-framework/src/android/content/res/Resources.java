// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.content.res;

import android.graphics.*;
import android.graphics.drawable.*;
import android.util.*;
import com.zydra.runtime.ZydraResourceTable;
import com.zydra.runtime.ZydraRuntimeBridge;
import java.io.*;

public class Resources {
    public static class NotFoundException extends RuntimeException {
        public NotFoundException() { super(); }
        public NotFoundException(String name) { super(name); }
        public NotFoundException(String name, Exception cause) { super(name, cause); }
    }

    public final class Theme {
        public void applyStyle(int resId, boolean force) {}
        public void setTo(Theme other) {}
        public TypedArray obtainStyledAttributes(int[] attrs) { return new TypedArray(Resources.this, attrs != null ? attrs.length : 0); }
        public TypedArray obtainStyledAttributes(int resid, int[] attrs) { return new TypedArray(Resources.this, attrs != null ? attrs.length : 0); }
        public TypedArray obtainStyledAttributes(AttributeSet set, int[] attrs, int defStyleAttr, int defStyleRes) {
            return new TypedArray(Resources.this, attrs != null ? attrs.length : 0);
        }
        public boolean resolveAttribute(int resid, TypedValue outValue, boolean resolveRefs) {
            return false;
        }
        public Resources getResources() { return Resources.this; }
        public Drawable getDrawable(int id) { return Resources.this.getDrawable(id, this); }
    }

    private static final Resources SYSTEM = new Resources(new AssetManager(), new DisplayMetrics(), new Configuration());

    private final AssetManager assets;
    private final DisplayMetrics displayMetrics;
    private final Configuration configuration;

    public Resources(AssetManager assets, DisplayMetrics metrics, Configuration config) {
        this.assets = assets != null ? assets : new AssetManager();
        this.displayMetrics = metrics != null ? metrics : new DisplayMetrics();
        this.configuration = config != null ? config : new Configuration();
    }

    public static Resources getSystem() { return SYSTEM; }
    public AssetManager getAssets() { return assets; }
    public DisplayMetrics getDisplayMetrics() { return displayMetrics; }
    public Configuration getConfiguration() { return configuration; }
    public Theme newTheme() { return new Theme(); }

    public void updateConfiguration(Configuration config, DisplayMetrics metrics) {
        if (config != null) this.configuration.setTo(config);
        if (metrics != null) this.displayMetrics.setTo(metrics);
    }

    private ZydraResourceTable table() {
        ZydraRuntimeBridge b = ZydraRuntimeBridge.get();
        return b != null ? b.resources() : ZydraResourceTable.empty();
    }

    public int getIdentifier(String name, String defType, String defPackage) {
        return table().getIdentifier(name, defType, defPackage);
    }

    public String getResourceName(int resid) {
        ZydraResourceTable.Entry e = table().get(resid);
        if (e != null) return e.typeName + "/" + e.name;
        return "0x" + Integer.toHexString(resid);
    }

    public String getResourceEntryName(int resid) {
        ZydraResourceTable.Entry e = table().get(resid);
        return e != null ? e.name : ("res_" + Integer.toHexString(resid));
    }

    public String getResourceTypeName(int resid) {
        ZydraResourceTable.Entry e = table().get(resid);
        return e != null ? e.typeName : "unknown";
    }

    public String getResourcePackageName(int resid) {
        ZydraRuntimeBridge b = ZydraRuntimeBridge.get();
        return b != null ? b.packageName : "android";
    }

    public String getString(int id) {
        String s = table().getString(id);
        return s != null ? s : "";
    }

    public String getString(int id, Object... formatArgs) {
        String fmt = getString(id);
        try { return String.format(configuration.locale, fmt, formatArgs); }
        catch (Throwable t) { return fmt; }
    }

    public CharSequence getText(int id) { return getString(id); }
    public CharSequence getText(int id, CharSequence def) {
        String s = table().getString(id);
        return s != null ? s : def;
    }

    public String[] getStringArray(int id) { return new String[0]; }
    public CharSequence[] getTextArray(int id) { return new CharSequence[0]; }
    public int[] getIntArray(int id) { return new int[0]; }

    public int getColor(int id) { return getColor(id, null); }
    public int getColor(int id, Theme theme) {
        Integer c = table().getColor(id);
        return c != null ? c : 0xFF000000;
    }

    public ColorStateList getColorStateList(int id) { return getColorStateList(id, null); }
    public ColorStateList getColorStateList(int id, Theme theme) {
        return ColorStateList.valueOf(getColor(id, theme));
    }

    public boolean getBoolean(int id) {
        ZydraResourceTable.Entry e = table().resolveRef(id, 6);
        return e != null && e.data != 0;
    }

    public int getInteger(int id) {
        ZydraResourceTable.Entry e = table().resolveRef(id, 6);
        return e != null ? e.data : 0;
    }

    public float getDimension(int id) {
        ZydraResourceTable.Entry e = table().resolveRef(id, 6);
        if (e != null && e.dataType == TypedValue.TYPE_DIMENSION) {
            return TypedValue.complexToDimension(e.data, displayMetrics);
        }
        return 0f;
    }

    public int getDimensionPixelSize(int id) { return Math.round(getDimension(id)); }
    public int getDimensionPixelOffset(int id) { return (int) getDimension(id); }

    public void getValue(int id, TypedValue outValue, boolean resolveRefs) {
        if (outValue == null) return;
        ZydraResourceTable.Entry e = resolveRefs ? table().resolveRef(id, 6) : table().get(id);
        if (e == null) {
            outValue.type = TypedValue.TYPE_NULL;
            outValue.data = 0;
            outValue.string = null;
            outValue.resourceId = 0;
            return;
        }
        outValue.type = e.dataType;
        outValue.data = e.data;
        outValue.string = e.stringValue;
        outValue.resourceId = e.resId;
    }

    public void getValueForDensity(int id, int density, TypedValue outValue, boolean resolveRefs) {
        getValue(id, outValue, resolveRefs);
    }

    public Drawable getDrawable(int id) { return getDrawable(id, null); }
    public Drawable getDrawable(int id, Theme theme) {
        ZydraResourceTable.Entry e = table().resolveRef(id, 6);
        if (e != null) {
            if (e.dataType >= TypedValue.TYPE_FIRST_COLOR_INT && e.dataType <= TypedValue.TYPE_LAST_COLOR_INT) {
                return new ColorDrawable(e.data);
            }
            if (e.stringValue != null) {
                ZydraRuntimeBridge b = ZydraRuntimeBridge.get();
                byte[] bytes = b != null ? b.readApkEntry(e.stringValue) : null;
                if (bytes != null) {
                    Bitmap bmp = BitmapFactory.decodeByteArray(bytes, 0, bytes.length);
                    if (bmp != null) return new BitmapDrawable(this, bmp);
                }
            }
        }
        return new ColorDrawable(0);
    }

    public Drawable getDrawableForDensity(int id, int density, Theme theme) {
        return getDrawable(id, theme);
    }

    public Typeface getFont(int id) {
        ZydraResourceTable.Entry e = table().resolveRef(id, 6);
        if (e != null && e.stringValue != null) {
            ZydraRuntimeBridge b = ZydraRuntimeBridge.get();
            byte[] bytes = b != null ? b.readApkEntry(e.stringValue) : null;
            if (bytes != null) {
                try {
                    java.awt.Font f = java.awt.Font.createFont(java.awt.Font.TRUETYPE_FONT, new ByteArrayInputStream(bytes));
                    return Typeface.DEFAULT;
                } catch (Throwable ignored) {}
            }
        }
        return Typeface.DEFAULT;
    }

    public InputStream openRawResource(int id) {
        ZydraResourceTable.Entry e = table().resolveRef(id, 6);
        if (e != null && e.stringValue != null) {
            ZydraRuntimeBridge b = ZydraRuntimeBridge.get();
            byte[] bytes = b != null ? b.readApkEntry(e.stringValue) : null;
            if (bytes != null) return new ByteArrayInputStream(bytes);
        }
        throw new NotFoundException("Raw resource 0x" + Integer.toHexString(id));
    }

    public InputStream openRawResource(int id, TypedValue value) {
        getValue(id, value, true);
        return openRawResource(id);
    }

    public TypedArray obtainTypedArray(int id) { return new TypedArray(this, 0); }
    public TypedArray obtainAttributes(AttributeSet set, int[] attrs) { return new TypedArray(this, attrs != null ? attrs.length : 0); }
}

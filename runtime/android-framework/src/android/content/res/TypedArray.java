// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.content.res;

import android.graphics.Typeface;
import android.graphics.drawable.Drawable;
import android.util.TypedValue;

public class TypedArray implements AutoCloseable {
    private final Resources resources;
    private final int length;

    public TypedArray(Resources resources, int length) {
        this.resources = resources;
        this.length = length;
    }

    public int length() { return length; }
    public int getIndexCount() { return 0; }
    public int getIndex(int at) { return 0; }
    public Resources getResources() { return resources; }
    public CharSequence getText(int index) { return null; }
    public String getString(int index) { return null; }
    public boolean getBoolean(int index, boolean defValue) { return defValue; }
    public int getInt(int index, int defValue) { return defValue; }
    public float getFloat(int index, float defValue) { return defValue; }
    public int getColor(int index, int defValue) { return defValue; }
    public ColorStateList getColorStateList(int index) { return null; }
    public int getInteger(int index, int defValue) { return defValue; }
    public float getDimension(int index, float defValue) { return defValue; }
    public int getDimensionPixelOffset(int index, int defValue) { return defValue; }
    public int getDimensionPixelSize(int index, int defValue) { return defValue; }
    public int getLayoutDimension(int index, int defValue) { return defValue; }
    public int getLayoutDimension(int index, String name) { return -2; }
    public float getFraction(int index, int base, int pbase, float defValue) { return defValue; }
    public int getResourceId(int index, int defValue) { return defValue; }
    public Drawable getDrawable(int index) { return null; }
    public Typeface getFont(int index) { return Typeface.DEFAULT; }
    public CharSequence[] getTextArray(int index) { return new CharSequence[0]; }
    public boolean getValue(int index, TypedValue outValue) { return false; }
    public int getType(int index) { return TypedValue.TYPE_NULL; }
    public boolean hasValue(int index) { return false; }
    public boolean hasValueOrEmpty(int index) { return false; }
    public void recycle() {}
    @Override public void close() { recycle(); }
}

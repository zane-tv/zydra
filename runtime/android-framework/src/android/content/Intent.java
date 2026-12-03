// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.content;

import android.net.Uri;
import android.os.Bundle;
import android.os.Parcel;
import android.os.Parcelable;
import java.io.Serializable;
import java.util.*;

public class Intent implements Parcelable, Cloneable {
    public static final String ACTION_MAIN = "android.intent.action.MAIN";
    public static final String ACTION_VIEW = "android.intent.action.VIEW";
    public static final String ACTION_SEND = "android.intent.action.SEND";
    public static final String CATEGORY_LAUNCHER = "android.intent.category.LAUNCHER";
    public static final String CATEGORY_DEFAULT = "android.intent.category.DEFAULT";
    public static final int FLAG_ACTIVITY_NEW_TASK = 0x10000000;
    public static final int FLAG_ACTIVITY_CLEAR_TOP = 0x04000000;
    public static final int FLAG_ACTIVITY_SINGLE_TOP = 0x20000000;

    private String mAction;
    private Uri mData;
    private String mType;
    private String mPackage;
    private ComponentName mComponent;
    private int mFlags;
    private final Set<String> mCategories = new LinkedHashSet<>();
    private Bundle mExtras;

    public Intent() {}
    public Intent(String action) { this.mAction = action; }
    public Intent(String action, Uri uri) { this.mAction = action; this.mData = uri; }
    public Intent(Context packageContext, Class<?> cls) {
        this.mComponent = new ComponentName(packageContext, cls);
    }
    public Intent(Intent o) {
        if (o != null) {
            mAction = o.mAction; mData = o.mData; mType = o.mType; mPackage = o.mPackage;
            mComponent = o.mComponent; mFlags = o.mFlags; mCategories.addAll(o.mCategories);
            if (o.mExtras != null) mExtras = new Bundle(o.mExtras);
        }
    }

    public String getAction() { return mAction; }
    public Intent setAction(String action) { mAction = action; return this; }
    public Uri getData() { return mData; }
    public String getDataString() { return mData != null ? mData.toString() : null; }
    public Intent setData(Uri data) { mData = data; return this; }
    public String getType() { return mType; }
    public Intent setType(String type) { mType = type; return this; }
    public Intent setDataAndType(Uri data, String type) { mData = data; mType = type; return this; }
    public Intent setDataAndNormalize(Uri data) { mData = data; return this; }
    public Intent setDataAndTypeAndNormalize(Uri data, String type) { mData = data; mType = type; return this; }
    public String getPackage() { return mPackage; }
    public Intent setPackage(String packageName) { mPackage = packageName; return this; }
    public ComponentName getComponent() { return mComponent; }
    public Intent setComponent(ComponentName component) { mComponent = component; return this; }
    public Intent setClass(Context ctx, Class<?> cls) { mComponent = new ComponentName(ctx, cls); return this; }
    public Intent setClassName(String pkg, String cls) { mComponent = new ComponentName(pkg, cls); return this; }
    public int getFlags() { return mFlags; }
    public Intent setFlags(int flags) { mFlags = flags; return this; }
    public Intent addFlags(int flags) { mFlags |= flags; return this; }
    public Intent addCategory(String category) { mCategories.add(category); return this; }
    public Set<String> getCategories() { return mCategories; }
    public boolean hasCategory(String category) { return mCategories.contains(category); }

    private Bundle ensureExtras() { if (mExtras == null) mExtras = new Bundle(); return mExtras; }
    public Bundle getExtras() { return mExtras != null ? new Bundle(mExtras) : null; }
    public boolean hasExtra(String name) { return mExtras != null && mExtras.containsKey(name); }
    public Intent putExtras(Bundle extras) { if (extras != null) ensureExtras().putAll(extras); return this; }
    public Intent putExtra(String name, boolean value) { ensureExtras().putBoolean(name, value); return this; }
    public Intent putExtra(String name, int value) { ensureExtras().putInt(name, value); return this; }
    public Intent putExtra(String name, long value) { ensureExtras().putLong(name, value); return this; }
    public Intent putExtra(String name, float value) { ensureExtras().putFloat(name, value); return this; }
    public Intent putExtra(String name, double value) { ensureExtras().putDouble(name, value); return this; }
    public Intent putExtra(String name, String value) { ensureExtras().putString(name, value); return this; }
    public Intent putExtra(String name, CharSequence value) { ensureExtras().putCharSequence(name, value); return this; }
    public Intent putExtra(String name, Parcelable value) { ensureExtras().putParcelable(name, value); return this; }
    public Intent putExtra(String name, Serializable value) { ensureExtras().putSerializable(name, value); return this; }
    public Intent putExtra(String name, Bundle value) { ensureExtras().putBundle(name, value); return this; }
    public Intent putExtra(String name, String[] value) { ensureExtras().putStringArray(name, value); return this; }
    public Intent putExtra(String name, int[] value) { ensureExtras().putIntArray(name, value); return this; }
    public Intent putExtra(String name, byte[] value) { ensureExtras().putByteArray(name, value); return this; }

    public boolean getBooleanExtra(String name, boolean def) { return mExtras != null ? mExtras.getBoolean(name, def) : def; }
    public int getIntExtra(String name, int def) { return mExtras != null ? mExtras.getInt(name, def) : def; }
    public long getLongExtra(String name, long def) { return mExtras != null ? mExtras.getLong(name, def) : def; }
    public float getFloatExtra(String name, float def) { return mExtras != null ? mExtras.getFloat(name, def) : def; }
    public double getDoubleExtra(String name, double def) { return mExtras != null ? mExtras.getDouble(name, def) : def; }
    public String getStringExtra(String name) { return mExtras != null ? mExtras.getString(name) : null; }
    public Bundle getBundleExtra(String name) { return mExtras != null ? mExtras.getBundle(name) : null; }
    public <T extends Parcelable> T getParcelableExtra(String name) { return mExtras != null ? mExtras.getParcelable(name) : null; }
    public Serializable getSerializableExtra(String name) { return mExtras != null ? mExtras.getSerializable(name) : null; }

    @Override public Object clone() { return new Intent(this); }
    @Override public int describeContents() { return 0; }
    @Override public void writeToParcel(Parcel out, int flags) {}
}

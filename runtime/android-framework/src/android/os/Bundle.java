// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.os;

import android.util.Size;
import android.util.SizeF;
import android.util.SparseArray;
import java.io.Serializable;
import java.util.*;

public final class Bundle extends BaseBundle implements Cloneable, Parcelable {
    public static final Bundle EMPTY = new Bundle();

    private ClassLoader mClassLoader;

    public Bundle() { super(); }
    public Bundle(ClassLoader loader) { this.mClassLoader = loader; }
    public Bundle(int capacity) { super(capacity); }
    public Bundle(Bundle b) { super(b); if (b != null) this.mClassLoader = b.mClassLoader; }
    public Bundle(PersistableBundle b) { super(b); }

    public void setClassLoader(ClassLoader loader) { this.mClassLoader = loader; }
    public ClassLoader getClassLoader() { return mClassLoader; }

    public void putAll(Bundle bundle) {
        if (bundle != null) mMap.putAll(bundle.mMap);
    }

    @Override
    public Object clone() { return new Bundle(this); }
    public Bundle deepCopy() { return new Bundle(this); }

    public void putByte(String key, byte value) { mMap.put(key, value); }
    public void putChar(String key, char value) { mMap.put(key, value); }
    public void putShort(String key, short value) { mMap.put(key, value); }
    public void putFloat(String key, float value) { mMap.put(key, value); }
    public void putCharSequence(String key, CharSequence value) { mMap.put(key, value); }
    public void putParcelable(String key, Parcelable value) { mMap.put(key, value); }
    public void putSize(String key, Size value) { mMap.put(key, value); }
    public void putSizeF(String key, SizeF value) { mMap.put(key, value); }
    public void putParcelableArray(String key, Parcelable[] value) { mMap.put(key, value); }
    public void putParcelableArrayList(String key, ArrayList<? extends Parcelable> value) { mMap.put(key, value); }
    public void putSparseParcelableArray(String key, SparseArray<? extends Parcelable> value) { mMap.put(key, value); }
    public void putIntegerArrayList(String key, ArrayList<Integer> value) { mMap.put(key, value); }
    public void putStringArrayList(String key, ArrayList<String> value) { mMap.put(key, value); }
    public void putCharSequenceArrayList(String key, ArrayList<CharSequence> value) { mMap.put(key, value); }
    public void putSerializable(String key, Serializable value) { mMap.put(key, value); }
    public void putByteArray(String key, byte[] value) { mMap.put(key, value); }
    public void putShortArray(String key, short[] value) { mMap.put(key, value); }
    public void putCharArray(String key, char[] value) { mMap.put(key, value); }
    public void putFloatArray(String key, float[] value) { mMap.put(key, value); }
    public void putCharSequenceArray(String key, CharSequence[] value) { mMap.put(key, value); }
    public void putBundle(String key, Bundle value) { mMap.put(key, value); }
    public void putBinder(String key, IBinder value) { mMap.put(key, value); }

    public byte getByte(String key) { return getByte(key, (byte) 0); }
    public Byte getByte(String key, byte def) { Object o = mMap.get(key); return (o instanceof Number n) ? n.byteValue() : def; }
    public char getChar(String key) { return getChar(key, (char) 0); }
    public char getChar(String key, char def) { Object o = mMap.get(key); return (o instanceof Character c) ? c : def; }
    public short getShort(String key) { return getShort(key, (short) 0); }
    public short getShort(String key, short def) { Object o = mMap.get(key); return (o instanceof Number n) ? n.shortValue() : def; }
    public float getFloat(String key) { return getFloat(key, 0f); }
    public float getFloat(String key, float def) { Object o = mMap.get(key); return (o instanceof Number n) ? n.floatValue() : def; }
    public CharSequence getCharSequence(String key) { return getCharSequence(key, null); }
    public CharSequence getCharSequence(String key, CharSequence def) { Object o = mMap.get(key); return (o instanceof CharSequence cs) ? cs : def; }
    public Bundle getBundle(String key) { Object o = mMap.get(key); return (o instanceof Bundle b) ? b : null; }
    @SuppressWarnings("unchecked")
    public <T extends Parcelable> T getParcelable(String key) { return (T) mMap.get(key); }
    @SuppressWarnings("unchecked")
    public <T> T getParcelable(String key, Class<T> clazz) {
        Object o = mMap.get(key);
        return (o != null && clazz.isInstance(o)) ? clazz.cast(o) : null;
    }
    public Parcelable[] getParcelableArray(String key) { Object o = mMap.get(key); return (o instanceof Parcelable[] a) ? a : null; }
    @SuppressWarnings("unchecked")
    public <T extends Parcelable> ArrayList<T> getParcelableArrayList(String key) { return (ArrayList<T>) mMap.get(key); }
    @SuppressWarnings("unchecked")
    public <T> ArrayList<T> getParcelableArrayList(String key, Class<? extends T> clazz) { return (ArrayList<T>) mMap.get(key); }
    @SuppressWarnings("unchecked")
    public <T extends Parcelable> SparseArray<T> getSparseParcelableArray(String key) { return (SparseArray<T>) mMap.get(key); }
    public Serializable getSerializable(String key) { Object o = mMap.get(key); return (o instanceof Serializable s) ? s : null; }
    public <T extends Serializable> T getSerializable(String key, Class<T> clazz) {
        Object o = mMap.get(key);
        return (o != null && clazz.isInstance(o)) ? clazz.cast(o) : null;
    }
    @SuppressWarnings("unchecked")
    public ArrayList<Integer> getIntegerArrayList(String key) { return (ArrayList<Integer>) mMap.get(key); }
    @SuppressWarnings("unchecked")
    public ArrayList<String> getStringArrayList(String key) { return (ArrayList<String>) mMap.get(key); }
    @SuppressWarnings("unchecked")
    public ArrayList<CharSequence> getCharSequenceArrayList(String key) { return (ArrayList<CharSequence>) mMap.get(key); }
    public byte[] getByteArray(String key) { Object o = mMap.get(key); return (o instanceof byte[] a) ? a : null; }
    public short[] getShortArray(String key) { Object o = mMap.get(key); return (o instanceof short[] a) ? a : null; }
    public char[] getCharArray(String key) { Object o = mMap.get(key); return (o instanceof char[] a) ? a : null; }
    public float[] getFloatArray(String key) { Object o = mMap.get(key); return (o instanceof float[] a) ? a : null; }
    public CharSequence[] getCharSequenceArray(String key) { Object o = mMap.get(key); return (o instanceof CharSequence[] a) ? a : null; }
    public IBinder getBinder(String key) { Object o = mMap.get(key); return (o instanceof IBinder b) ? b : null; }
    public Size getSize(String key) { Object o = mMap.get(key); return (o instanceof Size s) ? s : null; }
    public SizeF getSizeF(String key) { Object o = mMap.get(key); return (o instanceof SizeF s) ? s : null; }

    @Override public int describeContents() { return 0; }
    @Override public void writeToParcel(Parcel dest, int flags) {}
    public void readFromParcel(Parcel parcel) {}

    public static final Parcelable.Creator<Bundle> CREATOR = new Parcelable.Creator<>() {
        @Override public Bundle createFromParcel(Parcel in) { return new Bundle(); }
        @Override public Bundle[] newArray(int size) { return new Bundle[size]; }
    };
}

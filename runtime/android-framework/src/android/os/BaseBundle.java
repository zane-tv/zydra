// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.os;

import java.io.Serializable;
import java.util.*;

public class BaseBundle {
    protected final Map<String, Object> mMap = new LinkedHashMap<>();

    public BaseBundle() {}
    public BaseBundle(int capacity) {}
    public BaseBundle(BaseBundle b) {
        if (b != null) mMap.putAll(b.mMap);
    }

    public int size() { return mMap.size(); }
    public boolean isEmpty() { return mMap.isEmpty(); }
    public void clear() { mMap.clear(); }
    public boolean containsKey(String key) { return mMap.containsKey(key); }
    public Object get(String key) { return mMap.get(key); }
    public void remove(String key) { mMap.remove(key); }
    public Set<String> keySet() { return mMap.keySet(); }

    public void putAll(PersistableBundle bundle) {
        if (bundle != null) mMap.putAll(bundle.mMap);
    }

    public void putBoolean(String key, boolean value) { mMap.put(key, value); }
    public void putInt(String key, int value) { mMap.put(key, value); }
    public void putLong(String key, long value) { mMap.put(key, value); }
    public void putDouble(String key, double value) { mMap.put(key, value); }
    public void putString(String key, String value) { mMap.put(key, value); }
    public void putBooleanArray(String key, boolean[] value) { mMap.put(key, value); }
    public void putIntArray(String key, int[] value) { mMap.put(key, value); }
    public void putLongArray(String key, long[] value) { mMap.put(key, value); }
    public void putDoubleArray(String key, double[] value) { mMap.put(key, value); }
    public void putStringArray(String key, String[] value) { mMap.put(key, value); }

    public boolean getBoolean(String key) { return getBoolean(key, false); }
    public boolean getBoolean(String key, boolean defaultValue) {
        Object o = mMap.get(key);
        return (o instanceof Boolean b) ? b : defaultValue;
    }
    public int getInt(String key) { return getInt(key, 0); }
    public int getInt(String key, int defaultValue) {
        Object o = mMap.get(key);
        return (o instanceof Number n) ? n.intValue() : defaultValue;
    }
    public long getLong(String key) { return getLong(key, 0L); }
    public long getLong(String key, long defaultValue) {
        Object o = mMap.get(key);
        return (o instanceof Number n) ? n.longValue() : defaultValue;
    }
    public double getDouble(String key) { return getDouble(key, 0.0); }
    public double getDouble(String key, double defaultValue) {
        Object o = mMap.get(key);
        return (o instanceof Number n) ? n.doubleValue() : defaultValue;
    }
    public String getString(String key) { return getString(key, null); }
    public String getString(String key, String defaultValue) {
        Object o = mMap.get(key);
        return (o instanceof String s) ? s : defaultValue;
    }
    public boolean[] getBooleanArray(String key) {
        Object o = mMap.get(key);
        return (o instanceof boolean[] a) ? a : null;
    }
    public int[] getIntArray(String key) {
        Object o = mMap.get(key);
        return (o instanceof int[] a) ? a : null;
    }
    public long[] getLongArray(String key) {
        Object o = mMap.get(key);
        return (o instanceof long[] a) ? a : null;
    }
    public double[] getDoubleArray(String key) {
        Object o = mMap.get(key);
        return (o instanceof double[] a) ? a : null;
    }
    public String[] getStringArray(String key) {
        Object o = mMap.get(key);
        return (o instanceof String[] a) ? a : null;
    }
}

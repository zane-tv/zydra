// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.util;

import java.util.*;

public class SparseBooleanArray implements Cloneable {
    private final TreeMap<Integer, Boolean> map = new TreeMap<>();
    public SparseBooleanArray() {}
    public SparseBooleanArray(int initialCapacity) {}
    public void put(int key, boolean value) { map.put(key, value); }
    public void append(int key, boolean value) { map.put(key, value); }
    public boolean get(int key) { return map.getOrDefault(key, false); }
    public boolean get(int key, boolean def) { return map.getOrDefault(key, def); }
    public void delete(int key) { map.remove(key); }
    public void removeAt(int index) { map.remove(keyAt(index)); }
    public int size() { return map.size(); }
    public void clear() { map.clear(); }
    public int keyAt(int index) {
        int i = 0; for (Integer k : map.keySet()) { if (i++ == index) return k; }
        throw new IndexOutOfBoundsException(index);
    }
    public boolean valueAt(int index) {
        int i = 0; for (Boolean v : map.values()) { if (i++ == index) return v; }
        throw new IndexOutOfBoundsException(index);
    }
    public int indexOfKey(int key) {
        int i = 0; for (Integer k : map.keySet()) { if (k == key) return i; i++; }
        return -1;
    }
    @Override public SparseBooleanArray clone() { SparseBooleanArray c = new SparseBooleanArray(); c.map.putAll(map); return c; }
}

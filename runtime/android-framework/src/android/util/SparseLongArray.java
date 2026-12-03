// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.util;

import java.util.*;

public class SparseLongArray implements Cloneable {
    private final TreeMap<Integer, Long> map = new TreeMap<>();
    public SparseLongArray() {}
    public SparseLongArray(int initialCapacity) {}
    public void put(int key, long value) { map.put(key, value); }
    public void append(int key, long value) { map.put(key, value); }
    public long get(int key) { return map.getOrDefault(key, 0L); }
    public long get(int key, long def) { return map.getOrDefault(key, def); }
    public void delete(int key) { map.remove(key); }
    public void removeAt(int index) { map.remove(keyAt(index)); }
    public int size() { return map.size(); }
    public void clear() { map.clear(); }
    public int keyAt(int index) {
        int i = 0; for (Integer k : map.keySet()) { if (i++ == index) return k; }
        throw new IndexOutOfBoundsException(index);
    }
    public long valueAt(int index) {
        int i = 0; for (Long v : map.values()) { if (i++ == index) return v; }
        throw new IndexOutOfBoundsException(index);
    }
    public int indexOfKey(int key) {
        int i = 0; for (Integer k : map.keySet()) { if (k == key) return i; i++; }
        return -1;
    }
    public int indexOfValue(long value) {
        int i = 0; for (Long v : map.values()) { if (v == value) return i; i++; }
        return -1;
    }
    @Override public SparseLongArray clone() { SparseLongArray c = new SparseLongArray(); c.map.putAll(map); return c; }
}

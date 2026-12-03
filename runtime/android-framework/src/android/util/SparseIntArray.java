// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.util;

import java.util.*;

public class SparseIntArray implements Cloneable {
    private final TreeMap<Integer, Integer> map = new TreeMap<>();
    public SparseIntArray() {}
    public SparseIntArray(int initialCapacity) {}
    public void put(int key, int value) { map.put(key, value); }
    public void append(int key, int value) { map.put(key, value); }
    public int get(int key) { return map.getOrDefault(key, 0); }
    public int get(int key, int def) { return map.getOrDefault(key, def); }
    public void delete(int key) { map.remove(key); }
    public int size() { return map.size(); }
    public void clear() { map.clear(); }
    public int keyAt(int index) {
        int i = 0;
        for (Integer k : map.keySet()) { if (i++ == index) return k; }
        throw new IndexOutOfBoundsException(index);
    }
    public int valueAt(int index) {
        int i = 0;
        for (Integer v : map.values()) { if (i++ == index) return v; }
        throw new IndexOutOfBoundsException(index);
    }
    public int indexOfKey(int key) {
        int i = 0;
        for (Integer k : map.keySet()) { if (k == key) return i; i++; }
        return -1;
    }
    @Override
    public SparseIntArray clone() {
        SparseIntArray c = new SparseIntArray();
        c.map.putAll(this.map);
        return c;
    }
}

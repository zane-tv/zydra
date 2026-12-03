// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.util;

import java.util.*;

public class LongSparseArray<E> implements Cloneable {
    private final TreeMap<Long, E> map = new TreeMap<>();
    public LongSparseArray() {}
    public LongSparseArray(int initialCapacity) {}
    public void put(long key, E value) { map.put(key, value); }
    public void append(long key, E value) { map.put(key, value); }
    public E get(long key) { return map.get(key); }
    public E get(long key, E def) { return map.getOrDefault(key, def); }
    public void delete(long key) { map.remove(key); }
    public void remove(long key) { map.remove(key); }
    public int size() { return map.size(); }
    public void clear() { map.clear(); }
    public long keyAt(int index) {
        int i = 0;
        for (Long k : map.keySet()) { if (i++ == index) return k; }
        throw new IndexOutOfBoundsException(index);
    }
    public E valueAt(int index) {
        int i = 0;
        for (E v : map.values()) { if (i++ == index) return v; }
        throw new IndexOutOfBoundsException(index);
    }
    public int indexOfKey(long key) {
        int i = 0;
        for (Long k : map.keySet()) { if (k == key) return i; i++; }
        return -1;
    }
    @Override
    public LongSparseArray<E> clone() {
        LongSparseArray<E> c = new LongSparseArray<>();
        c.map.putAll(this.map);
        return c;
    }
}

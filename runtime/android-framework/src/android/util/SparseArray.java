// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.util;

import java.util.*;

public class SparseArray<E> implements Cloneable {
    private final TreeMap<Integer, E> map = new TreeMap<>();
    public SparseArray() {}
    public SparseArray(int initialCapacity) {}
    public void put(int key, E value) { map.put(key, value); }
    public void append(int key, E value) { map.put(key, value); }
    public E get(int key) { return map.get(key); }
    public E get(int key, E def) { return map.getOrDefault(key, def); }
    public void delete(int key) { map.remove(key); }
    public void remove(int key) { map.remove(key); }
    public void removeAt(int index) { map.remove(keyAt(index)); }
    public int size() { return map.size(); }
    public void clear() { map.clear(); }
    public boolean contains(int key) { return map.containsKey(key); }
    public int keyAt(int index) {
        int i = 0;
        for (Integer k : map.keySet()) { if (i++ == index) return k; }
        throw new IndexOutOfBoundsException(index);
    }
    public E valueAt(int index) {
        int i = 0;
        for (E v : map.values()) { if (i++ == index) return v; }
        throw new IndexOutOfBoundsException(index);
    }
    public void setValueAt(int index, E value) { map.put(keyAt(index), value); }
    public int indexOfKey(int key) {
        int i = 0;
        for (Integer k : map.keySet()) { if (k == key) return i; i++; }
        return -1;
    }
    public int indexOfValue(E value) {
        int i = 0;
        for (E v : map.values()) { if (v == value) return i; i++; }
        return -1;
    }
    @Override
    @SuppressWarnings("unchecked")
    public SparseArray<E> clone() {
        SparseArray<E> copy = new SparseArray<>();
        copy.map.putAll(this.map);
        return copy;
    }
}

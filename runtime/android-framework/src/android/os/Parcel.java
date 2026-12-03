// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.os;

import java.util.*;

public final class Parcel {
    private final List<Object> items = new ArrayList<>();
    private int pos = 0;

    private Parcel() {}

    public static Parcel obtain() { return new Parcel(); }
    public void recycle() { items.clear(); pos = 0; }
    public int dataPosition() { return pos; }
    public void setDataPosition(int pos) { this.pos = Math.max(0, pos); }
    public int dataSize() { return items.size(); }

    private void put(Object v) {
        if (pos < items.size()) items.set(pos, v);
        else items.add(v);
        pos++;
    }

    private Object take() {
        return pos < items.size() ? items.get(pos++) : null;
    }

    public void writeInt(int v) { put(v); }
    public int readInt() { Object o = take(); return (o instanceof Number n) ? n.intValue() : 0; }
    public void writeLong(long v) { put(v); }
    public long readLong() { Object o = take(); return (o instanceof Number n) ? n.longValue() : 0L; }
    public void writeFloat(float v) { put(v); }
    public float readFloat() { Object o = take(); return (o instanceof Number n) ? n.floatValue() : 0f; }
    public void writeDouble(double v) { put(v); }
    public double readDouble() { Object o = take(); return (o instanceof Number n) ? n.doubleValue() : 0.0; }
    public void writeByte(byte v) { put(v); }
    public byte readByte() { Object o = take(); return (o instanceof Number n) ? n.byteValue() : 0; }
    public void writeBoolean(boolean v) { put(v); }
    public boolean readBoolean() { Object o = take(); return (o instanceof Boolean b) && b; }
    public void writeString(String v) { put(v); }
    public String readString() { Object o = take(); return (o instanceof String s) ? s : null; }
    public void writeByteArray(byte[] b) { put(b); }
    public byte[] createByteArray() { Object o = take(); return (o instanceof byte[] a) ? a : null; }
    public void writeBundle(Bundle b) { put(b); }
    public Bundle readBundle() { Object o = take(); return (o instanceof Bundle b) ? b : null; }
    public Bundle readBundle(ClassLoader cl) { return readBundle(); }
    public void writeParcelable(Parcelable p, int flags) { put(p); }
    @SuppressWarnings("unchecked")
    public <T extends Parcelable> T readParcelable(ClassLoader loader) { return (T) take(); }
    public void writeStrongBinder(IBinder b) { put(b); }
    public IBinder readStrongBinder() { Object o = take(); return (o instanceof IBinder b) ? b : null; }
    public void writeValue(Object v) { put(v); }
    public Object readValue(ClassLoader loader) { return take(); }
    public byte[] marshall() { return new byte[0]; }
    public void unmarshall(byte[] data, int offset, int length) {}
}

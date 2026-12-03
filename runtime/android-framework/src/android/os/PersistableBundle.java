// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.os;

public final class PersistableBundle extends BaseBundle implements Cloneable, Parcelable {
    public static final PersistableBundle EMPTY = new PersistableBundle();
    public PersistableBundle() { super(); }
    public PersistableBundle(int capacity) { super(capacity); }
    public PersistableBundle(PersistableBundle b) { super(b); }
    public void putPersistableBundle(String key, PersistableBundle value) { mMap.put(key, value); }
    public PersistableBundle getPersistableBundle(String key) {
        Object o = mMap.get(key);
        return (o instanceof PersistableBundle b) ? b : null;
    }
    @Override public Object clone() { return new PersistableBundle(this); }
    @Override public int describeContents() { return 0; }
    @Override public void writeToParcel(Parcel dest, int flags) {}
}

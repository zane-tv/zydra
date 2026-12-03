// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.os;

public final class UserHandle implements Parcelable {
    private final int mHandle;

    public UserHandle(int h) { this.mHandle = h; }
    public static UserHandle getUserHandleForUid(int uid) { return new UserHandle(uid / 100000); }
    public int getIdentifier() { return mHandle; }
    @Override public int hashCode() { return mHandle; }
    @Override public boolean equals(Object o) { return (o instanceof UserHandle u) && u.mHandle == mHandle; }
    @Override public int describeContents() { return 0; }
    @Override public void writeToParcel(Parcel dest, int flags) { dest.writeInt(mHandle); }
}

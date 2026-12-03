// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view;

import android.os.Parcel;
import android.os.Parcelable;

public abstract class InputEvent implements Parcelable {
    public abstract int getDeviceId();
    public abstract int getSource();
    public abstract long getEventTime();
    public boolean isFromSource(int source) { return (getSource() & source) == source; }
    @Override public int describeContents() { return 0; }
    @Override public void writeToParcel(Parcel out, int flags) {}
}

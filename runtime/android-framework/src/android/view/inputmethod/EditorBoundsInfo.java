// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view.inputmethod;

import android.graphics.RectF;
import android.os.Parcel;
import android.os.Parcelable;

public final class EditorBoundsInfo implements Parcelable {
    public static final class Builder {
        public Builder() {}
        public Builder setEditorBounds(RectF bounds) { return this; }
        public Builder setHandwritingBounds(RectF bounds) { return this; }
        public EditorBoundsInfo build() { return new EditorBoundsInfo(); }
    }
    @Override public int describeContents() { return 0; }
    @Override public void writeToParcel(Parcel dest, int flags) {}
}

// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view.inputmethod;

import android.graphics.Matrix;
import android.graphics.RectF;
import android.os.Parcel;
import android.os.Parcelable;

public final class CursorAnchorInfo implements Parcelable {
    public static final int FLAG_HAS_VISIBLE_REGION = 0x01;
    public static final int FLAG_HAS_INVISIBLE_REGION = 0x02;
    public static final int FLAG_IS_RTL = 0x04;

    public static final class Builder {
        public Builder() {}
        public Builder setSelectionRange(int newStart, int newEnd) { return this; }
        public Builder setComposingText(int composingTextStart, CharSequence composingText) { return this; }
        public Builder setInsertionMarkerLocation(float horizontalPosition, float lineTop, float lineBaseline, float lineBottom, int flags) { return this; }
        public Builder addCharacterBounds(int index, float left, float top, float right, float bottom, int flags) { return this; }
        public Builder setMatrix(Matrix matrix) { return this; }
        public Builder setEditorBoundsInfo(EditorBoundsInfo bounds) { return this; }
        public Builder addVisibleLineBounds(float left, float top, float right, float bottom) { return this; }
        public Builder reset() { return this; }
        public CursorAnchorInfo build() { return new CursorAnchorInfo(); }
    }

    @Override public int describeContents() { return 0; }
    @Override public void writeToParcel(Parcel dest, int flags) {}
}

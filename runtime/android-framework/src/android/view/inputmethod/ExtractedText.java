// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view.inputmethod;

import android.os.Parcel;
import android.os.Parcelable;

public class ExtractedText implements Parcelable {
    public CharSequence text;
    public int startOffset;
    public int partialStartOffset = -1;
    public int partialEndOffset = -1;
    public int selectionStart;
    public int selectionEnd;
    public int flags;
    public CharSequence hint;
    @Override public int describeContents() { return 0; }
    @Override public void writeToParcel(Parcel dest, int flags) {}
}

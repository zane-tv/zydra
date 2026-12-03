// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view.inputmethod;

import android.os.Bundle;
import android.os.LocaleList;
import android.os.Parcel;
import android.os.Parcelable;
import java.util.*;

public class EditorInfo implements Parcelable {
    public static final int IME_MASK_ACTION = 0x000000ff;
    public static final int IME_ACTION_UNSPECIFIED = 0x00000000;
    public static final int IME_ACTION_NONE = 0x00000001;
    public static final int IME_ACTION_GO = 0x00000002;
    public static final int IME_ACTION_SEARCH = 0x00000003;
    public static final int IME_ACTION_SEND = 0x00000004;
    public static final int IME_ACTION_NEXT = 0x00000005;
    public static final int IME_ACTION_DONE = 0x00000006;
    public static final int IME_ACTION_PREVIOUS = 0x00000007;
    public static final int IME_FLAG_NO_EXTRACT_UI = 0x10000000;
    public static final int IME_FLAG_NO_FULLSCREEN = 0x20000000;

    public int inputType = 0;
    public int imeOptions = 0;
    public String privateImeOptions;
    public CharSequence actionLabel;
    public int actionId = 0;
    public int initialSelStart = -1;
    public int initialSelEnd = -1;
    public int initialCapsMode = 0;
    public CharSequence hintText;
    public CharSequence label;
    public String packageName;
    public int fieldId = 0;
    public String fieldName;
    public Bundle extras;
    public LocaleList hintLocales;
    public String[] contentMimeTypes;

    public void setInitialSurroundingText(CharSequence sourceText) {}
    public void setInitialSurroundingSubText(CharSequence subText, int subTextStart) {}
    public void setSupportedHandwritingGestures(List<?> gestures) {}
    public void setSupportedHandwritingGesturePreviews(Set<?> gestures) {}

    @Override public int describeContents() { return 0; }
    @Override public void writeToParcel(Parcel dest, int flags) {}
}

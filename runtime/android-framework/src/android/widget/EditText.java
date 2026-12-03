// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.widget;

import android.content.Context;
import android.util.AttributeSet;

public class EditText extends TextView {
    public EditText(Context context) {
        super(context);
        setFocusable(true);
        setFocusableInTouchMode(true);
        setClickable(true);
    }
    public EditText(Context context, AttributeSet attrs) { this(context); }
    public EditText(Context context, AttributeSet attrs, int defStyleAttr) { this(context); }
    public void setSelection(int index) {}
    public void setSelection(int start, int stop) {}
}

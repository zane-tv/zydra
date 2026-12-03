// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.widget;

import android.content.Context;
import android.util.Log;

public class Toast {
    public static final int LENGTH_SHORT = 0;
    public static final int LENGTH_LONG = 1;

    private CharSequence text;

    public Toast(Context context) {}

    public static Toast makeText(Context context, CharSequence text, int duration) {
        Toast t = new Toast(context);
        t.text = text;
        return t;
    }

    public static Toast makeText(Context context, int resId, int duration) {
        return makeText(context, context != null ? context.getText(resId) : "", duration);
    }

    public void show() {
        Log.i("Toast", String.valueOf(text));
    }
    public void cancel() {}
}

// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.widget;

import android.content.Context;
import android.graphics.drawable.GradientDrawable;
import android.util.AttributeSet;
import android.view.Gravity;

public class Button extends TextView {
    public Button(Context context) {
        super(context);
        setClickable(true);
        setFocusable(true);
        setGravity(Gravity.CENTER);
        float d = context != null ? context.getResources().getDisplayMetrics().density : 2.625f;
        setPadding(Math.round(16 * d), Math.round(10 * d), Math.round(16 * d), Math.round(10 * d));
        GradientDrawable bg = new GradientDrawable();
        bg.setColor(0xFF6750A4);
        bg.setCornerRadius(10f * d);
        setBackground(bg);
        setTextColor(0xFFFFFFFF);
    }
    public Button(Context context, AttributeSet attrs) { this(context); }
    public Button(Context context, AttributeSet attrs, int defStyleAttr) { this(context); }
}

// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.text;

import android.graphics.Paint;

public class TextPaint extends Paint {
    public int bgColor;
    public float baselineShift;
    public int linkColor;
    public int[] drawableState;
    public float density = 1.0f;
    public float underlineThickness;

    public TextPaint() { super(ANTI_ALIAS_FLAG); }
    public TextPaint(int flags) { super(flags | ANTI_ALIAS_FLAG); }
    public TextPaint(Paint p) { super(p); }

    public void set(TextPaint tp) {
        super.set(tp);
        if (tp != null) {
            this.bgColor = tp.bgColor;
            this.baselineShift = tp.baselineShift;
            this.linkColor = tp.linkColor;
            this.drawableState = tp.drawableState;
            this.density = tp.density;
        }
    }
}

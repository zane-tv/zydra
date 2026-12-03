// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.text.style;

import android.graphics.Typeface;
import android.text.TextPaint;

public class StyleSpan extends MetricAffectingSpan {
    private final int style;
    public StyleSpan(int style) { this.style = style; }
    public int getStyle() { return style; }
    @Override public void updateDrawState(TextPaint ds) { apply(ds); }
    @Override public void updateMeasureState(TextPaint ds) { apply(ds); }
    private void apply(TextPaint ds) {
        if (ds != null) ds.setTypeface(Typeface.create(ds.getTypeface(), style));
    }
}

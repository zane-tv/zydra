// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.text.style;

import android.graphics.Typeface;
import android.text.TextPaint;

public class TypefaceSpan extends MetricAffectingSpan {
    private final String family;
    private final Typeface typeface;
    public TypefaceSpan(String family) { this.family = family; this.typeface = null; }
    public TypefaceSpan(Typeface typeface) { this.family = null; this.typeface = typeface; }
    public String getFamily() { return family; }
    public Typeface getTypeface() { return typeface; }
    @Override public void updateDrawState(TextPaint ds) { apply(ds); }
    @Override public void updateMeasureState(TextPaint ds) { apply(ds); }
    private void apply(TextPaint ds) {
        if (ds == null) return;
        if (typeface != null) ds.setTypeface(typeface);
        else if (family != null) ds.setTypeface(Typeface.create(family, Typeface.NORMAL));
    }
}

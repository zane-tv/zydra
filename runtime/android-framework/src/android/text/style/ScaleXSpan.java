// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.text.style;

import android.text.TextPaint;

public class ScaleXSpan extends MetricAffectingSpan {
    private final float proportion;
    public ScaleXSpan(float proportion) { this.proportion = proportion; }
    public float getScaleX() { return proportion; }
    @Override public void updateDrawState(TextPaint ds) { updateMeasureState(ds); }
    @Override public void updateMeasureState(TextPaint ds) {
        if (ds != null) ds.setTextScaleX(ds.getTextScaleX() * proportion);
    }
}

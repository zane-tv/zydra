// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.text.style;

import android.text.TextPaint;

public class RelativeSizeSpan extends MetricAffectingSpan {
    private final float proportion;
    public RelativeSizeSpan(float proportion) { this.proportion = proportion; }
    public float getSizeChange() { return proportion; }
    @Override public void updateDrawState(TextPaint ds) { updateMeasureState(ds); }
    @Override public void updateMeasureState(TextPaint ds) {
        if (ds != null) ds.setTextSize(ds.getTextSize() * proportion);
    }
}

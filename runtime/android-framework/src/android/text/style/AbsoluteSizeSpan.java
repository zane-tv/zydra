// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.text.style;

import android.text.TextPaint;

public class AbsoluteSizeSpan extends MetricAffectingSpan {
    private final int size;
    private final boolean dip;
    public AbsoluteSizeSpan(int size) { this(size, false); }
    public AbsoluteSizeSpan(int size, boolean dip) { this.size = size; this.dip = dip; }
    public int getSize() { return size; }
    public boolean getDip() { return dip; }
    @Override public void updateDrawState(TextPaint ds) { updateMeasureState(ds); }
    @Override public void updateMeasureState(TextPaint ds) {
        if (ds != null) ds.setTextSize(dip ? size * ds.density : size);
    }
}

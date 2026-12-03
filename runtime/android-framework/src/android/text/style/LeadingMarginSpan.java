// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.text.style;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.text.Layout;

public interface LeadingMarginSpan extends ParagraphStyle {
    int getLeadingMargin(boolean first);
    void drawLeadingMargin(Canvas c, Paint p, int x, int dir, int top, int baseline, int bottom, CharSequence text, int start, int end, boolean first, Layout layout);

    class Standard implements LeadingMarginSpan {
        private final int first;
        private final int rest;
        public Standard(int first, int rest) { this.first = first; this.rest = rest; }
        public Standard(int every) { this(every, every); }
        @Override public int getLeadingMargin(boolean f) { return f ? first : rest; }
        @Override public void drawLeadingMargin(Canvas c, Paint p, int x, int dir, int top, int baseline, int bottom, CharSequence text, int start, int end, boolean first, Layout layout) {}
    }
}

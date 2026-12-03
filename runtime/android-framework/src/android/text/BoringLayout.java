// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.text;

import android.graphics.Paint;

public class BoringLayout extends Layout {
    public static class Metrics extends Paint.FontMetricsInt {
        public int width;
    }

    public BoringLayout(CharSequence source, TextPaint paint, int outerwidth, Alignment align,
                        float spacingmult, float spacingadd, Metrics metrics, boolean includepad) {
        super(source, paint, outerwidth, align, spacingmult, spacingadd);
    }

    public static Metrics isBoring(CharSequence text, TextPaint paint) { return null; }
    public static Metrics isBoring(CharSequence text, TextPaint paint, Metrics metrics) { return null; }
    public static Metrics isBoring(CharSequence text, TextPaint paint, TextDirectionHeuristic textDir, boolean useFallbackLineSpacing, Metrics metrics) {
        return null;
    }

    @Override public int getLineCount() { return 1; }
    @Override public int getLineTop(int line) { return line == 0 ? 0 : Math.round(mPaint.getTextSize() * 1.2f); }
    @Override public int getLineDescent(int line) { return 4; }
    @Override public int getLineStart(int line) { return line == 0 ? 0 : mText.length(); }
    @Override public int getParagraphDirection(int line) { return DIR_LEFT_TO_RIGHT; }
    @Override public boolean getLineContainsTab(int line) { return false; }
    @Override public Directions getLineDirections(int line) { return new Directions(new int[] { 0, 0 }); }
    @Override public int getTopPadding() { return 0; }
    @Override public int getBottomPadding() { return 0; }
    @Override public int getEllipsisStart(int line) { return 0; }
    @Override public int getEllipsisCount(int line) { return 0; }
}

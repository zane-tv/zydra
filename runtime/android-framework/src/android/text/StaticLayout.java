// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.text;

import android.graphics.Paint;
import java.util.*;

public class StaticLayout extends Layout {
    public static final class Builder {
        private final CharSequence source;
        private final int start, end;
        private final TextPaint paint;
        private final int width;
        private Alignment alignment = Alignment.ALIGN_NORMAL;
        private float spacingMult = 1f;
        private float spacingAdd = 0f;
        private boolean includePad = true;
        private int maxLines = Integer.MAX_VALUE;
        private TextUtils.TruncateAt ellipsize;

        private Builder(CharSequence source, int start, int end, TextPaint paint, int width) {
            this.source = source != null ? source : "";
            this.start = Math.max(0, start);
            this.end = Math.min(this.source.length(), Math.max(this.start, end));
            this.paint = paint != null ? paint : new TextPaint();
            this.width = Math.max(1, width);
        }

        public static Builder obtain(CharSequence source, int start, int end, TextPaint paint, int width) {
            return new Builder(source, start, end, paint, width);
        }

        public Builder setAlignment(Alignment alignment) { this.alignment = alignment; return this; }
        public Builder setLineSpacing(float add, float mult) { this.spacingAdd = add; this.spacingMult = mult; return this; }
        public Builder setIncludePad(boolean includePad) { this.includePad = includePad; return this; }
        public Builder setMaxLines(int maxLines) { this.maxLines = Math.max(1, maxLines); return this; }
        public Builder setEllipsize(TextUtils.TruncateAt ellipsize) { this.ellipsize = ellipsize; return this; }
        public Builder setEllipsizedWidth(int ellipsizedWidth) { return this; }
        public Builder setTextDirection(TextDirectionHeuristic textDir) { return this; }
        public Builder setBreakStrategy(int breakStrategy) { return this; }
        public Builder setHyphenationFrequency(int hyphenationFrequency) { return this; }
        public Builder setJustificationMode(int justificationMode) { return this; }
        public Builder setUseLineSpacingFromFallbacks(boolean use) { return this; }
        public Builder setIndents(int[] leftIndents, int[] rightIndents) { return this; }
        public Builder setLineBreakConfig(android.graphics.text.LineBreakConfig lineBreakConfig) { return this; }
        public Builder setUseBoundsForWidth(boolean useBoundsForWidth) { return this; }
        public Builder setShiftDrawingOffsetForStartOverhang(boolean shift) { return this; }

        public StaticLayout build() {
            return new StaticLayout(source.subSequence(start, end), paint, width, alignment,
                    spacingMult, spacingAdd, includePad, maxLines);
        }
    }

    private final List<Integer> lineStarts = new ArrayList<>();
    private final List<Integer> lineTops = new ArrayList<>();
    private final int descent;

    public StaticLayout(CharSequence source, TextPaint paint, int width, Alignment align,
                        float spacingmult, float spacingadd, boolean includepad) {
        this(source, paint, width, align, spacingmult, spacingadd, includepad, Integer.MAX_VALUE);
    }

    public StaticLayout(CharSequence source, int bufstart, int bufend, TextPaint paint, int outerwidth,
                        Alignment align, float spacingmult, float spacingadd, boolean includepad) {
        this(source != null ? source.subSequence(bufstart, bufend) : "", paint, outerwidth, align,
                spacingmult, spacingadd, includepad, Integer.MAX_VALUE);
    }

    private StaticLayout(CharSequence source, TextPaint paint, int width, Alignment align,
                         float spacingMult, float spacingAdd, boolean includePad, int maxLines) {
        super(source, paint, width, align, spacingMult, spacingAdd);
        Paint.FontMetricsInt fm = mPaint.getFontMetricsInt();
        this.descent = Math.max(2, fm.descent);
        int baseLineHeight = Math.max(12, Math.round((fm.descent - fm.ascent) * spacingMult + spacingAdd));

        String text = mText.toString();
        int len = text.length();
        int pos = 0;
        int y = 0;
        lineStarts.add(0);
        lineTops.add(0);

        if (len == 0) {
            lineStarts.add(0);
            lineTops.add(baseLineHeight);
            return;
        }

        while (pos < len && lineStarts.size() <= maxLines) {
            int nl = text.indexOf('\n', pos);
            int segEnd = nl >= 0 ? nl : len;
            if (segEnd == pos) {
                pos = nl + 1;
                y += baseLineHeight;
                lineStarts.add(pos);
                lineTops.add(y);
                continue;
            }
            int fit = mPaint.breakText(text.substring(pos, segEnd), true, Math.max(1, mWidth), null);
            if (fit <= 0) fit = 1;
            int lineEnd = pos + fit;
            if (lineEnd < segEnd) {
                int lastSpace = text.lastIndexOf(' ', lineEnd);
                if (lastSpace > pos) lineEnd = lastSpace + 1;
            } else if (nl >= 0 && lineEnd == nl) {
                lineEnd = nl + 1;
            }
            pos = lineEnd;
            y += baseLineHeight;
            lineStarts.add(pos);
            lineTops.add(y);
        }
    }

    @Override public int getLineCount() { return Math.max(1, lineStarts.size() - 1); }
    @Override public int getLineTop(int line) {
        return lineTops.get(Math.max(0, Math.min(line, lineTops.size() - 1)));
    }
    @Override public int getLineDescent(int line) { return descent; }
    @Override public int getLineStart(int line) {
        return lineStarts.get(Math.max(0, Math.min(line, lineStarts.size() - 1)));
    }
    @Override public int getParagraphDirection(int line) { return DIR_LEFT_TO_RIGHT; }
    @Override public boolean getLineContainsTab(int line) { return false; }
    @Override public Directions getLineDirections(int line) { return new Directions(new int[] { 0, 0 }); }
    @Override public int getTopPadding() { return 0; }
    @Override public int getBottomPadding() { return 0; }
    @Override public int getEllipsisStart(int line) { return 0; }
    @Override public int getEllipsisCount(int line) { return 0; }
    public boolean isFallbackLineSpacingEnabled() { return true; }
    public boolean isUseBoundsForWidthEnabled() { return false; }
}

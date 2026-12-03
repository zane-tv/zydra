// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.text;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.Rect;
import java.util.*;

public abstract class Layout {
    public static final int DIR_LEFT_TO_RIGHT = 1;
    public static final int DIR_RIGHT_TO_LEFT = -1;

    public enum Alignment { ALIGN_NORMAL, ALIGN_OPPOSITE, ALIGN_CENTER }

    public static class Directions {
        final int[] mDirections;
        public Directions(int[] dirs) { this.mDirections = dirs; }
    }

    protected final CharSequence mText;
    protected final TextPaint mPaint;
    protected final int mWidth;
    protected final Alignment mAlignment;
    protected final float mSpacingMult;
    protected final float mSpacingAdd;

    protected Layout(CharSequence text, TextPaint paint, int width, Alignment align, float spacingMult, float spacingAdd) {
        this.mText = text != null ? text : "";
        this.mPaint = paint != null ? paint : new TextPaint();
        this.mWidth = Math.max(0, width);
        this.mAlignment = align != null ? align : Alignment.ALIGN_NORMAL;
        this.mSpacingMult = spacingMult;
        this.mSpacingAdd = spacingAdd;
    }

    public static float getDesiredWidth(CharSequence source, TextPaint paint) {
        return getDesiredWidth(source, 0, source != null ? source.length() : 0, paint);
    }

    public static float getDesiredWidth(CharSequence source, int start, int end, TextPaint paint) {
        if (source == null || end <= start || paint == null) return 0f;
        float max = 0f;
        String sub = source.subSequence(Math.max(0, start), Math.min(source.length(), end)).toString();
        for (String line : sub.split("\n", -1)) {
            max = Math.max(max, paint.measureText(line));
        }
        return max;
    }

    public final CharSequence getText() { return mText; }
    public final TextPaint getPaint() { return mPaint; }
    public final int getWidth() { return mWidth; }
    public final Alignment getAlignment() { return mAlignment; }
    public final float getSpacingMultiplier() { return mSpacingMult; }
    public final float getSpacingAdd() { return mSpacingAdd; }
    public int getHeight() { return getLineTop(getLineCount()); }

    public abstract int getLineCount();
    public abstract int getLineTop(int line);
    public abstract int getLineDescent(int line);
    public abstract int getLineStart(int line);
    public abstract int getParagraphDirection(int line);
    public abstract boolean getLineContainsTab(int line);
    public abstract Directions getLineDirections(int line);
    public abstract int getTopPadding();
    public abstract int getBottomPadding();
    public abstract int getEllipsisStart(int line);
    public abstract int getEllipsisCount(int line);

    public final int getLineBottom(int line) { return getLineTop(line + 1); }
    public final int getLineBaseline(int line) { return getLineTop(line + 1) - getLineDescent(line); }
    public final int getLineAscent(int line) { return getLineTop(line) - (getLineTop(line + 1) - getLineDescent(line)); }
    public final int getLineEnd(int line) { return getLineStart(line + 1); }
    public int getLineVisibleEnd(int line) {
        int end = getLineEnd(line);
        while (end > getLineStart(line) && Character.isWhitespace(mText.charAt(end - 1))) end--;
        return end;
    }

    public float getLineWidth(int line) {
        int s = getLineStart(line);
        int e = getLineVisibleEnd(line);
        return e > s ? mPaint.measureText(mText, s, e) : 0f;
    }

    public float getLineMax(int line) { return getLineWidth(line); }

    public float getLineLeft(int line) {
        if (mAlignment == Alignment.ALIGN_CENTER) return Math.max(0f, (mWidth - getLineWidth(line)) * 0.5f);
        if (mAlignment == Alignment.ALIGN_OPPOSITE) return Math.max(0f, mWidth - getLineWidth(line));
        return 0f;
    }

    public float getLineRight(int line) { return getLineLeft(line) + getLineWidth(line); }

    public int getLineForVertical(int vertical) {
        int n = getLineCount();
        for (int i = 0; i < n; i++) {
            if (vertical < getLineBottom(i)) return i;
        }
        return Math.max(0, n - 1);
    }

    public int getLineForOffset(int offset) {
        int n = getLineCount();
        for (int i = 0; i < n; i++) {
            if (offset < getLineEnd(i)) return i;
        }
        return Math.max(0, n - 1);
    }

    public float getPrimaryHorizontal(int offset) {
        int line = getLineForOffset(offset);
        int start = getLineStart(line);
        int clamped = Math.max(start, Math.min(offset, mText.length()));
        return getLineLeft(line) + mPaint.measureText(mText, start, clamped);
    }

    public float getSecondaryHorizontal(int offset) { return getPrimaryHorizontal(offset); }

    public int getOffsetForHorizontal(int line, float horiz) {
        int start = getLineStart(line);
        int end = getLineVisibleEnd(line);
        float left = getLineLeft(line);
        for (int i = start; i < end; i++) {
            float x = left + mPaint.measureText(mText, start, i + 1);
            if (x >= horiz) return i;
        }
        return end;
    }

    public boolean isRtlCharAt(int offset) { return false; }

    public void draw(Canvas c) { draw(c, null, null, 0); }

    public void draw(Canvas canvas, Path highlight, Paint highlightPaint, int cursorOffsetVertical) {
        if (canvas == null) return;
        int n = getLineCount();
        for (int i = 0; i < n; i++) {
            int s = getLineStart(i);
            int e = getLineVisibleEnd(i);
            if (e <= s) continue;
            float x = getLineLeft(i);
            float y = getLineBaseline(i);
            canvas.drawText(mText, s, e, x, y, mPaint);
        }
    }
}

// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.widget;

import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.*;
import android.text.*;
import android.util.*;
import android.view.*;

public class TextView extends View {
    private CharSequence mText = "";
    private CharSequence mHint = "";
    private final TextPaint mTextPaint = new TextPaint(Paint.ANTI_ALIAS_FLAG);
    private int mTextColor = Color.BLACK;
    private int mHintColor = 0xFF888888;
    private int mGravity = Gravity.LEFT | Gravity.TOP;
    private int mMaxLines = Integer.MAX_VALUE;

    public TextView(Context context) {
        super(context);
        float density = context != null ? context.getResources().getDisplayMetrics().density : 2.625f;
        mTextPaint.setTextSize(16f * density);
        mTextPaint.setColor(mTextColor);
    }
    public TextView(Context context, AttributeSet attrs) { this(context); }
    public TextView(Context context, AttributeSet attrs, int defStyleAttr) { this(context); }

    public CharSequence getText() { return mText; }
    public void setText(CharSequence text) {
        this.mText = text != null ? text : "";
        requestLayout();
        invalidate();
    }
    public void setText(int resid) { setText(getResources().getText(resid)); }
    public CharSequence getHint() { return mHint; }
    public void setHint(CharSequence hint) { this.mHint = hint != null ? hint : ""; invalidate(); }
    public void setTextColor(int color) { this.mTextColor = color; mTextPaint.setColor(color); invalidate(); }
    public void setTextColor(ColorStateList colors) { if (colors != null) setTextColor(colors.getDefaultColor()); }
    public int getCurrentTextColor() { return mTextColor; }
    public void setTextSize(float sizeSp) { setTextSize(TypedValue.COMPLEX_UNIT_SP, sizeSp); }
    public void setTextSize(int unit, float size) {
        mTextPaint.setTextSize(TypedValue.applyDimension(unit, size, getResources().getDisplayMetrics()));
        requestLayout();
        invalidate();
    }
    public float getTextSize() { return mTextPaint.getTextSize(); }
    public void setTypeface(Typeface tf) { mTextPaint.setTypeface(tf); requestLayout(); invalidate(); }
    public void setTypeface(Typeface tf, int style) { setTypeface(Typeface.create(tf, style)); }
    public Typeface getTypeface() { return mTextPaint.getTypeface(); }
    public void setGravity(int gravity) { mGravity = gravity; invalidate(); }
    public int getGravity() { return mGravity; }
    public void setMaxLines(int maxLines) { mMaxLines = Math.max(1, maxLines); requestLayout(); invalidate(); }
    public void setSingleLine(boolean singleLine) { if (singleLine) setMaxLines(1); }
    public TextPaint getPaint() { return mTextPaint; }

    @Override
    protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
        int maxW = MeasureSpec.getMode(widthMeasureSpec) == MeasureSpec.UNSPECIFIED
                ? 10000 : Math.max(1, MeasureSpec.getSize(widthMeasureSpec) - mPaddingLeft - mPaddingRight);
        CharSequence display = mText.length() > 0 ? mText : mHint;
        StaticLayout layout = StaticLayout.Builder.obtain(display, 0, display.length(), mTextPaint, maxW)
                .setMaxLines(mMaxLines).build();
        int desiredW = Math.round(Layout.getDesiredWidth(display, mTextPaint)) + mPaddingLeft + mPaddingRight;
        int desiredH = layout.getHeight() + mPaddingTop + mPaddingBottom;
        setMeasuredDimension(
                resolveSize(Math.max(desiredW, mMinWidth), widthMeasureSpec),
                resolveSize(Math.max(desiredH, mMinHeight), heightMeasureSpec));
    }

    @Override
    protected void onDraw(Canvas canvas) {
        CharSequence display = mText.length() > 0 ? mText : mHint;
        if (display.length() == 0) return;
        mTextPaint.setColor(mText.length() > 0 ? mTextColor : mHintColor);
        int contentW = Math.max(1, getWidth() - mPaddingLeft - mPaddingRight);
        Layout.Alignment align = Layout.Alignment.ALIGN_NORMAL;
        int hGrav = mGravity & Gravity.HORIZONTAL_GRAVITY_MASK;
        if (hGrav == Gravity.CENTER_HORIZONTAL) align = Layout.Alignment.ALIGN_CENTER;
        else if (hGrav == Gravity.RIGHT) align = Layout.Alignment.ALIGN_OPPOSITE;
        StaticLayout layout = StaticLayout.Builder.obtain(display, 0, display.length(), mTextPaint, contentW)
                .setAlignment(align)
                .setMaxLines(mMaxLines)
                .build();
        int dy = mPaddingTop;
        int vGrav = mGravity & Gravity.VERTICAL_GRAVITY_MASK;
        if (vGrav == Gravity.CENTER_VERTICAL) {
            dy = Math.max(mPaddingTop, (getHeight() - layout.getHeight()) / 2);
        } else if (vGrav == Gravity.BOTTOM) {
            dy = Math.max(mPaddingTop, getHeight() - mPaddingBottom - layout.getHeight());
        }
        canvas.save();
        canvas.translate(mPaddingLeft, dy);
        layout.draw(canvas);
        canvas.restore();
    }
}

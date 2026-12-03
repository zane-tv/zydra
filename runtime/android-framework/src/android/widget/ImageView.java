// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.widget;

import android.content.Context;
import android.graphics.*;
import android.graphics.drawable.*;
import android.util.AttributeSet;
import android.view.View;

public class ImageView extends View {
    public enum ScaleType { MATRIX, FIT_XY, FIT_START, FIT_CENTER, FIT_END, CENTER, CENTER_CROP, CENTER_INSIDE }

    private Drawable mDrawable;
    private ScaleType mScaleType = ScaleType.FIT_CENTER;

    public ImageView(Context context) { super(context); }
    public ImageView(Context context, AttributeSet attrs) { super(context); }
    public ImageView(Context context, AttributeSet attrs, int defStyleAttr) { super(context); }

    public void setImageDrawable(Drawable drawable) { this.mDrawable = drawable; requestLayout(); invalidate(); }
    public Drawable getDrawable() { return mDrawable; }
    public void setImageBitmap(Bitmap bm) { setImageDrawable(bm != null ? new BitmapDrawable(getResources(), bm) : null); }
    public void setImageResource(int resId) { setImageDrawable(resId != 0 ? getResources().getDrawable(resId) : null); }
    public void setScaleType(ScaleType scaleType) { this.mScaleType = scaleType != null ? scaleType : ScaleType.FIT_CENTER; invalidate(); }
    public ScaleType getScaleType() { return mScaleType; }

    @Override
    protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
        int dw = mDrawable != null ? Math.max(0, mDrawable.getIntrinsicWidth()) : 0;
        int dh = mDrawable != null ? Math.max(0, mDrawable.getIntrinsicHeight()) : 0;
        setMeasuredDimension(
                resolveSize(Math.max(dw + mPaddingLeft + mPaddingRight, mMinWidth), widthMeasureSpec),
                resolveSize(Math.max(dh + mPaddingTop + mPaddingBottom, mMinHeight), heightMeasureSpec));
    }

    @Override
    protected void onDraw(Canvas canvas) {
        if (mDrawable == null) return;
        mDrawable.setBounds(mPaddingLeft, mPaddingTop, getWidth() - mPaddingRight, getHeight() - mPaddingBottom);
        mDrawable.draw(canvas);
    }
}

// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.widget;

import android.content.Context;
import android.util.AttributeSet;
import android.view.*;

public class LinearLayout extends ViewGroup {
    public static final int HORIZONTAL = 0;
    public static final int VERTICAL = 1;

    public static class LayoutParams extends MarginLayoutParams {
        public float weight = 0f;
        public int gravity = -1;
        public LayoutParams(Context c, AttributeSet attrs) { super(c, attrs); }
        public LayoutParams(int width, int height) { super(width, height); }
        public LayoutParams(int width, int height, float weight) { super(width, height); this.weight = weight; }
        public LayoutParams(ViewGroup.LayoutParams p) { super(p); }
    }

    private int mOrientation = HORIZONTAL;
    private int mGravity = Gravity.LEFT | Gravity.TOP;

    public LinearLayout(Context context) { super(context); }
    public LinearLayout(Context context, AttributeSet attrs) { super(context, attrs); }
    public LinearLayout(Context context, AttributeSet attrs, int defStyleAttr) { super(context, attrs, defStyleAttr); }

    public int getOrientation() { return mOrientation; }
    public void setOrientation(int orientation) { mOrientation = orientation; requestLayout(); }
    public void setGravity(int gravity) { mGravity = gravity; requestLayout(); }
    public int getGravity() { return mGravity; }

    @Override
    protected LayoutParams generateDefaultLayoutParams() {
        return new LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT);
    }

    @Override
    protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
        int totalW = mPaddingLeft + mPaddingRight;
        int totalH = mPaddingTop + mPaddingBottom;
        int maxW = 0, maxH = 0;
        for (int i = 0; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child.getVisibility() == GONE) continue;
            measureChildWithMargins(child, widthMeasureSpec, 0, heightMeasureSpec, 0);
            int ml = 0, mr = 0, mt = 0, mb = 0;
            if (child.getLayoutParams() instanceof MarginLayoutParams mlp) {
                ml = mlp.leftMargin; mr = mlp.rightMargin; mt = mlp.topMargin; mb = mlp.bottomMargin;
            }
            int cw = child.getMeasuredWidth() + ml + mr;
            int ch = child.getMeasuredHeight() + mt + mb;
            if (mOrientation == VERTICAL) {
                totalH += ch;
                maxW = Math.max(maxW, cw);
            } else {
                totalW += cw;
                maxH = Math.max(maxH, ch);
            }
        }
        if (mOrientation == VERTICAL) {
            setMeasuredDimension(resolveSize(Math.max(maxW + mPaddingLeft + mPaddingRight, mMinWidth), widthMeasureSpec),
                    resolveSize(Math.max(totalH, mMinHeight), heightMeasureSpec));
        } else {
            setMeasuredDimension(resolveSize(Math.max(totalW, mMinWidth), widthMeasureSpec),
                    resolveSize(Math.max(maxH + mPaddingTop + mPaddingBottom, mMinHeight), heightMeasureSpec));
        }
    }

    @Override
    protected void onLayout(boolean changed, int l, int t, int r, int b) {
        int curX = mPaddingLeft;
        int curY = mPaddingTop;
        for (int i = 0; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child.getVisibility() == GONE) continue;
            int ml = 0, mr = 0, mt = 0, mb = 0;
            if (child.getLayoutParams() instanceof MarginLayoutParams mlp) {
                ml = mlp.leftMargin; mr = mlp.rightMargin; mt = mlp.topMargin; mb = mlp.bottomMargin;
            }
            int cw = child.getMeasuredWidth();
            int ch = child.getMeasuredHeight();
            if (mOrientation == VERTICAL) {
                child.layout(curX + ml, curY + mt, curX + ml + cw, curY + mt + ch);
                curY += mt + ch + mb;
            } else {
                child.layout(curX + ml, curY + mt, curX + ml + cw, curY + mt + ch);
                curX += ml + cw + mr;
            }
        }
    }
}

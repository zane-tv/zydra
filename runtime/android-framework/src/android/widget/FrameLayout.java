// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.widget;

import android.content.Context;
import android.util.AttributeSet;
import android.view.*;

public class FrameLayout extends ViewGroup {
    public static class LayoutParams extends MarginLayoutParams {
        public int gravity = -1;
        public LayoutParams(Context c, AttributeSet attrs) { super(c, attrs); }
        public LayoutParams(int width, int height) { super(width, height); }
        public LayoutParams(int width, int height, int gravity) { super(width, height); this.gravity = gravity; }
        public LayoutParams(ViewGroup.LayoutParams source) { super(source); }
    }

    public FrameLayout(Context context) { super(context); }
    public FrameLayout(Context context, AttributeSet attrs) { super(context, attrs); }
    public FrameLayout(Context context, AttributeSet attrs, int defStyleAttr) { super(context, attrs, defStyleAttr); }

    @Override
    protected LayoutParams generateDefaultLayoutParams() {
        return new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT);
    }

    @Override
    protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
        int maxW = 0, maxH = 0;
        for (int i = 0; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child.getVisibility() == GONE) continue;
            measureChildWithMargins(child, widthMeasureSpec, 0, heightMeasureSpec, 0);
            int mw = child.getMeasuredWidth();
            int mh = child.getMeasuredHeight();
            if (child.getLayoutParams() instanceof MarginLayoutParams mlp) {
                mw += mlp.leftMargin + mlp.rightMargin;
                mh += mlp.topMargin + mlp.bottomMargin;
            }
            maxW = Math.max(maxW, mw);
            maxH = Math.max(maxH, mh);
        }
        maxW = Math.max(maxW + mPaddingLeft + mPaddingRight, mMinWidth);
        maxH = Math.max(maxH + mPaddingTop + mPaddingBottom, mMinHeight);
        setMeasuredDimension(resolveSize(maxW, widthMeasureSpec), resolveSize(maxH, heightMeasureSpec));
    }

    @Override
    protected void onLayout(boolean changed, int left, int top, int right, int bottom) {
        int parentW = right - left;
        int parentH = bottom - top;
        for (int i = 0; i < getChildCount(); i++) {
            View child = getChildAt(i);
            if (child.getVisibility() == GONE) continue;
            int ml = 0, mt = 0, mr = 0, mb = 0;
            int grav = Gravity.TOP | Gravity.LEFT;
            ViewGroup.LayoutParams lp = child.getLayoutParams();
            if (lp instanceof MarginLayoutParams mlp) {
                ml = mlp.leftMargin; mt = mlp.topMargin; mr = mlp.rightMargin; mb = mlp.bottomMargin;
            }
            if (lp instanceof LayoutParams flp && flp.gravity != -1) grav = flp.gravity;
            int cw = child.getMeasuredWidth();
            int ch = child.getMeasuredHeight();
            int cl = mPaddingLeft + ml;
            int ct = mPaddingTop + mt;
            int hGrav = grav & Gravity.HORIZONTAL_GRAVITY_MASK;
            int vGrav = grav & Gravity.VERTICAL_GRAVITY_MASK;
            if (hGrav == Gravity.CENTER_HORIZONTAL) cl = (parentW - cw) / 2;
            else if (hGrav == Gravity.RIGHT) cl = parentW - mPaddingRight - mr - cw;
            if (vGrav == Gravity.CENTER_VERTICAL) ct = (parentH - ch) / 2;
            else if (vGrav == Gravity.BOTTOM) ct = parentH - mPaddingBottom - mb - ch;
            child.layout(cl, ct, cl + cw, ct + ch);
        }
    }
}

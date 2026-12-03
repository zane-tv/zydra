// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view;

import android.content.Context;
import android.graphics.*;
import android.util.AttributeSet;
import java.util.*;

public abstract class ViewGroup extends View implements ViewParent, ViewManager {
    public static class LayoutParams {
        public static final int MATCH_PARENT = -1;
        public static final int FILL_PARENT = -1;
        public static final int WRAP_CONTENT = -2;

        public int width;
        public int height;

        public LayoutParams(Context c, AttributeSet attrs) {
            this(WRAP_CONTENT, WRAP_CONTENT);
        }
        public LayoutParams(int width, int height) {
            this.width = width;
            this.height = height;
        }
        public LayoutParams(LayoutParams source) {
            if (source != null) { this.width = source.width; this.height = source.height; }
            else { this.width = WRAP_CONTENT; this.height = WRAP_CONTENT; }
        }
    }

    public static class MarginLayoutParams extends LayoutParams {
        public int leftMargin;
        public int topMargin;
        public int rightMargin;
        public int bottomMargin;

        public MarginLayoutParams(Context c, AttributeSet attrs) { super(c, attrs); }
        public MarginLayoutParams(int width, int height) { super(width, height); }
        public MarginLayoutParams(MarginLayoutParams source) {
            super(source);
            if (source != null) {
                leftMargin = source.leftMargin; topMargin = source.topMargin;
                rightMargin = source.rightMargin; bottomMargin = source.bottomMargin;
            }
        }
        public MarginLayoutParams(LayoutParams source) { super(source); }

        public void setMargins(int left, int top, int right, int bottom) {
            leftMargin = left; topMargin = top; rightMargin = right; bottomMargin = bottom;
        }
        public void setMarginStart(int start) { leftMargin = start; }
        public void setMarginEnd(int end) { rightMargin = end; }
        public int getMarginStart() { return leftMargin; }
        public int getMarginEnd() { return rightMargin; }
    }

    public interface OnHierarchyChangeListener {
        void onChildViewAdded(View parent, View child);
        void onChildViewRemoved(View parent, View child);
    }

    protected final List<View> mChildren = new ArrayList<>();
    protected boolean mClipChildren = true;
    protected boolean mClipToPadding = true;
    private View mTouchTarget;
    private OnHierarchyChangeListener mHierarchyListener;

    public ViewGroup(Context context) { super(context); }
    public ViewGroup(Context context, AttributeSet attrs) { super(context, attrs); }
    public ViewGroup(Context context, AttributeSet attrs, int defStyleAttr) { super(context, attrs, defStyleAttr); }
    public ViewGroup(Context context, AttributeSet attrs, int defStyleAttr, int defStyleRes) { super(context, attrs, defStyleAttr, defStyleRes); }

    public int getChildCount() { return mChildren.size(); }
    public View getChildAt(int index) {
        return (index >= 0 && index < mChildren.size()) ? mChildren.get(index) : null;
    }
    public int indexOfChild(View child) { return mChildren.indexOf(child); }

    public void addView(View child) { addView(child, -1); }
    public void addView(View child, int index) {
        if (child == null) return;
        LayoutParams params = child.getLayoutParams();
        if (params == null) params = generateDefaultLayoutParams();
        addView(child, index, params);
    }
    public void addView(View child, int width, int height) {
        LayoutParams params = generateDefaultLayoutParams();
        params.width = width;
        params.height = height;
        addView(child, -1, params);
    }
    @Override
    public void addView(View child, LayoutParams params) { addView(child, -1, params); }
    public void addView(View child, int index, LayoutParams params) {
        if (child == null) return;
        if (child.mParent instanceof ViewGroup oldParent) {
            oldParent.removeView(child);
        }
        if (params != null) child.mLayoutParams = checkLayoutParams(params) ? params : generateLayoutParams(params);
        else if (child.mLayoutParams == null) child.mLayoutParams = generateDefaultLayoutParams();
        child.mParent = this;
        if (index < 0 || index >= mChildren.size()) mChildren.add(child);
        else mChildren.add(index, child);
        if (mAttachedToWindow) child.dispatchAttachedToWindow();
        if (mHierarchyListener != null) mHierarchyListener.onChildViewAdded(this, child);
        requestLayout();
        invalidate();
    }

    protected boolean addViewInLayout(View child, int index, LayoutParams params) {
        return addViewInLayout(child, index, params, false);
    }

    protected boolean addViewInLayout(View child, int index, LayoutParams params, boolean preventRequestLayout) {
        if (child == null) return false;
        if (child.mParent instanceof ViewGroup oldParent) {
            oldParent.removeView(child);
        }
        if (params != null) child.mLayoutParams = checkLayoutParams(params) ? params : generateLayoutParams(params);
        else if (child.mLayoutParams == null) child.mLayoutParams = generateDefaultLayoutParams();
        child.mParent = this;
        if (index < 0 || index >= mChildren.size()) mChildren.add(child);
        else mChildren.add(index, child);
        if (mAttachedToWindow) child.dispatchAttachedToWindow();
        if (mHierarchyListener != null) mHierarchyListener.onChildViewAdded(this, child);
        if (!preventRequestLayout) requestLayout();
        invalidate();
        return true;
    }

    @Override
    public void updateViewLayout(View view, LayoutParams params) {
        if (view != null) {
            view.setLayoutParams(params);
            requestLayout();
        }
    }

    @Override
    public void removeView(View view) {
        if (view == null) return;
        if (mChildren.remove(view)) {
            if (view.mAttachedToWindow) view.dispatchDetachedFromWindow();
            view.mParent = null;
            if (mHierarchyListener != null) mHierarchyListener.onChildViewRemoved(this, view);
            requestLayout();
            invalidate();
        }
    }

    public void removeViewInLayout(View view) {
        if (view == null) return;
        if (mChildren.remove(view)) {
            if (view.mAttachedToWindow) view.dispatchDetachedFromWindow();
            view.mParent = null;
            if (mHierarchyListener != null) mHierarchyListener.onChildViewRemoved(this, view);
            invalidate();
        }
    }

    public void removeViewsInLayout(int start, int count) {
        for (int i = 0; i < count && start < mChildren.size(); i++) {
            removeViewInLayout(mChildren.get(start));
        }
    }

    public void removeAllViewsInLayout() {
        List<View> copy = new ArrayList<>(mChildren);
        mChildren.clear();
        for (View v : copy) {
            if (v.mAttachedToWindow) v.dispatchDetachedFromWindow();
            v.mParent = null;
            if (mHierarchyListener != null) mHierarchyListener.onChildViewRemoved(this, v);
        }
        invalidate();
    }

    public void removeViewAt(int index) {
        if (index >= 0 && index < mChildren.size()) {
            removeView(mChildren.get(index));
        }
    }

    public void removeAllViews() {
        List<View> copy = new ArrayList<>(mChildren);
        mChildren.clear();
        for (View v : copy) {
            if (v.mAttachedToWindow) v.dispatchDetachedFromWindow();
            v.mParent = null;
            if (mHierarchyListener != null) mHierarchyListener.onChildViewRemoved(this, v);
        }
        requestLayout();
        invalidate();
    }

    public void setOnHierarchyChangeListener(OnHierarchyChangeListener l) { mHierarchyListener = l; }
    public void setClipChildren(boolean clipChildren) { mClipChildren = clipChildren; }
    public boolean getClipChildren() { return mClipChildren; }
    public void setClipToPadding(boolean clipToPadding) { mClipToPadding = clipToPadding; }
    public boolean getClipToPadding() { return mClipToPadding; }
    public void setDescendantFocusability(int focusability) {}
    public void setMotionEventSplittingEnabled(boolean split) {}

    protected LayoutParams generateDefaultLayoutParams() {
        return new LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT);
    }
    public LayoutParams generateLayoutParams(AttributeSet attrs) { return generateDefaultLayoutParams(); }
    protected LayoutParams generateLayoutParams(LayoutParams p) { return p != null ? p : generateDefaultLayoutParams(); }
    protected boolean checkLayoutParams(LayoutParams p) { return p != null; }

    public static int getChildMeasureSpec(int spec, int padding, int childDimension) {
        int specMode = MeasureSpec.getMode(spec);
        int specSize = Math.max(0, MeasureSpec.getSize(spec) - padding);
        if (childDimension >= 0) {
            return MeasureSpec.makeMeasureSpec(childDimension, MeasureSpec.EXACTLY);
        } else if (childDimension == LayoutParams.MATCH_PARENT) {
            return switch (specMode) {
                case MeasureSpec.EXACTLY -> MeasureSpec.makeMeasureSpec(specSize, MeasureSpec.EXACTLY);
                case MeasureSpec.AT_MOST -> MeasureSpec.makeMeasureSpec(specSize, MeasureSpec.AT_MOST);
                default -> MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED);
            };
        } else {
            return switch (specMode) {
                case MeasureSpec.EXACTLY, MeasureSpec.AT_MOST -> MeasureSpec.makeMeasureSpec(specSize, MeasureSpec.AT_MOST);
                default -> MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED);
            };
        }
    }

    protected void measureChild(View child, int parentWidthMeasureSpec, int parentHeightMeasureSpec) {
        LayoutParams lp = child.getLayoutParams();
        if (lp == null) lp = generateDefaultLayoutParams();
        int childW = getChildMeasureSpec(parentWidthMeasureSpec, mPaddingLeft + mPaddingRight, lp.width);
        int childH = getChildMeasureSpec(parentHeightMeasureSpec, mPaddingTop + mPaddingBottom, lp.height);
        child.measure(childW, childH);
    }

    protected void measureChildWithMargins(View child, int parentWidthMeasureSpec, int widthUsed,
                                           int parentHeightMeasureSpec, int heightUsed) {
        LayoutParams lp = child.getLayoutParams();
        int ml = 0, mr = 0, mt = 0, mb = 0;
        if (lp instanceof MarginLayoutParams mlp) {
            ml = mlp.leftMargin; mr = mlp.rightMargin; mt = mlp.topMargin; mb = mlp.bottomMargin;
        }
        int childW = getChildMeasureSpec(parentWidthMeasureSpec, mPaddingLeft + mPaddingRight + ml + mr + widthUsed,
                lp != null ? lp.width : LayoutParams.WRAP_CONTENT);
        int childH = getChildMeasureSpec(parentHeightMeasureSpec, mPaddingTop + mPaddingBottom + mt + mb + heightUsed,
                lp != null ? lp.height : LayoutParams.WRAP_CONTENT);
        child.measure(childW, childH);
    }

    @Override
    public void dispatchAttachedToWindow() {
        super.dispatchAttachedToWindow();
        for (View child : new ArrayList<>(mChildren)) {
            child.dispatchAttachedToWindow();
        }
    }

    @Override
    public void dispatchDetachedFromWindow() {
        for (View child : new ArrayList<>(mChildren)) {
            child.dispatchDetachedFromWindow();
        }
        super.dispatchDetachedFromWindow();
    }

    @Override
    protected void dispatchDraw(Canvas canvas) {
        for (View child : new ArrayList<>(mChildren)) {
            if (child.getVisibility() != VISIBLE) continue;
            drawChild(canvas, child, android.os.SystemClock.uptimeMillis());
        }
    }

    protected boolean drawChild(Canvas canvas, View child, long drawingTime) {
        int save = canvas.save();
        canvas.translate(child.mLeft - mScrollX + child.mTranslationX, child.mTop - mScrollY + child.mTranslationY);
        if (child.mScaleX != 1f || child.mScaleY != 1f || child.mRotation != 0f) {
            canvas.translate(child.mPivotX, child.mPivotY);
            if (child.mRotation != 0f) canvas.rotate(child.mRotation);
            if (child.mScaleX != 1f || child.mScaleY != 1f) canvas.scale(child.mScaleX, child.mScaleY);
            canvas.translate(-child.mPivotX, -child.mPivotY);
        }
        if (mClipChildren && child.getWidth() > 0 && child.getHeight() > 0) {
            canvas.clipRect(0, 0, child.getWidth(), child.getHeight());
        }
        child.draw(canvas);
        canvas.restoreToCount(save);
        return false;
    }

    public boolean onInterceptTouchEvent(MotionEvent ev) { return false; }

    @Override
    public boolean dispatchTouchEvent(MotionEvent ev) {
        if (!mEnabled || mVisibility != VISIBLE) return false;
        int action = ev.getActionMasked();
        if (action == MotionEvent.ACTION_DOWN) {
            mTouchTarget = null;
            if (!onInterceptTouchEvent(ev)) {
                float x = ev.getX() + mScrollX;
                float y = ev.getY() + mScrollY;
                for (int i = mChildren.size() - 1; i >= 0; i--) {
                    View child = mChildren.get(i);
                    if (child.getVisibility() != VISIBLE) continue;
                    if (x >= child.mLeft && x < child.mRight && y >= child.mTop && y < child.mBottom) {
                        MotionEvent childEv = MotionEvent.obtain(ev);
                        childEv.offsetLocation(mScrollX - child.mLeft, mScrollY - child.mTop);
                        boolean handled = child.dispatchTouchEvent(childEv);
                        childEv.recycle();
                        if (handled) {
                            mTouchTarget = child;
                            return true;
                        }
                    }
                }
            }
        } else if (mTouchTarget != null) {
            MotionEvent childEv = MotionEvent.obtain(ev);
            childEv.offsetLocation(mScrollX - mTouchTarget.mLeft, mScrollY - mTouchTarget.mTop);
            boolean handled = mTouchTarget.dispatchTouchEvent(childEv);
            childEv.recycle();
            if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
                mTouchTarget = null;
            }
            return handled;
        }
        return super.dispatchTouchEvent(ev);
    }

    @Override
    public WindowInsets dispatchApplyWindowInsets(WindowInsets insets) {
        WindowInsets res = super.dispatchApplyWindowInsets(insets);
        for (View child : new ArrayList<>(mChildren)) {
            child.dispatchApplyWindowInsets(res);
        }
        return res;
    }

    @Override
    @SuppressWarnings("unchecked")
    public <T extends View> T findViewById(int id) {
        if (id == NO_ID) return null;
        if (mID == id) return (T) this;
        for (View child : mChildren) {
            T found = child.findViewById(id);
            if (found != null) return found;
        }
        return null;
    }

    @Override
    @SuppressWarnings("unchecked")
    public <T extends View> T findViewWithTag(Object tag) {
        if (tag == null) return null;
        if (tag.equals(mTag)) return (T) this;
        for (View child : mChildren) {
            T found = child.findViewWithTag(tag);
            if (found != null) return found;
        }
        return null;
    }

    @Override public void requestTransparentRegion(View child) {}
    @Override public void invalidateChild(View child, Rect r) { invalidate(); }
    @Override public ViewParent invalidateChildInParent(int[] location, Rect r) { invalidate(); return mParent; }
    @Override public void requestChildFocus(View child, View focused) { if (mParent != null) mParent.requestChildFocus(this, focused); }
    @Override public void recomputeViewAttributes(View child) {}
    @Override public void clearChildFocus(View child) {}
    @Override public boolean getChildVisibleRect(View child, Rect r, Point offset) { return true; }
    @Override public View focusSearch(View v, int direction) { return null; }
    @Override public void bringChildToFront(View child) {
        if (mChildren.remove(child)) { mChildren.add(child); invalidate(); }
    }
    @Override public void focusableViewAvailable(View v) {}
    @Override public void requestDisallowInterceptTouchEvent(boolean disallowIntercept) {}
    @Override public boolean requestChildRectangleOnScreen(View child, Rect rectangle, boolean immediate) { return false; }
    @Override public void childDrawableStateChanged(View child) {}
    @Override public void onDescendantInvalidated(View child, View target) {
        if (mParent != null) mParent.onDescendantInvalidated(this, target);
    }

    public boolean shouldDelayChildPressedState() {
        return false;
    }
}

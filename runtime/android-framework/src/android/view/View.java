// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view;

import android.content.Context;
import android.content.res.Resources;
import android.graphics.*;
import android.graphics.drawable.*;
import android.os.*;
import android.util.*;
import java.util.*;

public class View implements Drawable.Callback, KeyEvent.Callback {
    public static final int NO_ID = -1;
    public static final int VISIBLE = 0x00000000;
    public static final int INVISIBLE = 0x00000004;
    public static final int GONE = 0x00000008;
    public static final int LAYER_TYPE_NONE = 0;
    public static final int LAYER_TYPE_SOFTWARE = 1;
    public static final int LAYER_TYPE_HARDWARE = 2;
    public static final int LAYOUT_DIRECTION_LTR = 0;
    public static final int LAYOUT_DIRECTION_RTL = 1;
    public static final int LAYOUT_DIRECTION_INHERIT = 2;
    public static final int LAYOUT_DIRECTION_LOCALE = 3;
    public static final int FOCUS_UP = 33;
    public static final int FOCUS_DOWN = 130;
    public static final int FOCUS_LEFT = 17;
    public static final int FOCUS_RIGHT = 66;
    public static final int FOCUS_FORWARD = 2;
    public static final int FOCUS_BACKWARD = 1;
    public static final int FOCUSABLE = 0x00000001;
    public static final int NOT_FOCUSABLE = 0x00000000;
    public static final int FOCUSABLE_AUTO = 0x00000010;
    public static final int IMPORTANT_FOR_ACCESSIBILITY_AUTO = 0;
    public static final int IMPORTANT_FOR_ACCESSIBILITY_YES = 1;
    public static final int IMPORTANT_FOR_ACCESSIBILITY_NO = 2;
    public static final int IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS = 4;
    public static final int IMPORTANT_FOR_AUTOFILL_AUTO = 0;
    public static final int IMPORTANT_FOR_AUTOFILL_YES = 1;
    public static final int IMPORTANT_FOR_AUTOFILL_NO = 2;
    public static final int IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS = 8;
    public static final int OVER_SCROLL_ALWAYS = 0;
    public static final int OVER_SCROLL_IF_CONTENT_SCROLLS = 1;
    public static final int OVER_SCROLL_NEVER = 2;
    public static final int SCROLL_AXIS_NONE = 0;
    public static final int SCROLL_AXIS_HORIZONTAL = 1;
    public static final int SCROLL_AXIS_VERTICAL = 2;
    public static final int TEXT_ALIGNMENT_INHERIT = 0;
    public static final int TEXT_DIRECTION_INHERIT = 0;
    public static final int SYSTEM_UI_FLAG_VISIBLE = 0;
    public static final int SYSTEM_UI_FLAG_LAYOUT_STABLE = 0x00000100;
    public static final int SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN = 0x00000400;
    public static final int SYSTEM_UI_FLAG_LIGHT_STATUS_BAR = 0x00002000;

    public interface OnClickListener { void onClick(View v); }
    public interface OnLongClickListener { boolean onLongClick(View v); }
    public interface OnTouchListener { boolean onTouch(View v, MotionEvent event); }
    public interface OnKeyListener { boolean onKey(View v, int keyCode, KeyEvent event); }
    public interface OnFocusChangeListener { void onFocusChange(View v, boolean hasFocus); }
    public interface OnAttachStateChangeListener {
        void onViewAttachedToWindow(View v);
        void onViewDetachedFromWindow(View v);
    }
    public interface OnLayoutChangeListener {
        void onLayoutChange(View v, int left, int top, int right, int bottom,
                            int oldLeft, int oldTop, int oldRight, int oldBottom);
    }
    public interface OnApplyWindowInsetsListener {
        WindowInsets onApplyWindowInsets(View v, WindowInsets insets);
    }
    public interface OnDragListener {
        boolean onDrag(View v, DragEvent event);
    }
    public interface OnGenericMotionListener {
        boolean onGenericMotion(View v, MotionEvent event);
    }
    public interface OnHoverListener {
        boolean onHover(View v, MotionEvent event);
    }
    public static class DragShadowBuilder {
        public DragShadowBuilder() {}
        public DragShadowBuilder(View view) {}
        public void onProvideShadowMetrics(Point outShadowSize, Point outShadowTouchPoint) {}
        public void onDrawShadow(Canvas canvas) {}
    }
    public interface OnCreateContextMenuListener {
        void onCreateContextMenu(Object menu, View v, Object menuInfo);
    }

    public static class AccessibilityDelegate {
        public void sendAccessibilityEvent(View host, int eventType) {}
        public void sendAccessibilityEventUnchecked(View host, android.view.accessibility.AccessibilityEvent event) {}
        public boolean dispatchPopulateAccessibilityEvent(View host, android.view.accessibility.AccessibilityEvent event) { return false; }
        public void onPopulateAccessibilityEvent(View host, android.view.accessibility.AccessibilityEvent event) {}
        public void onInitializeAccessibilityEvent(View host, android.view.accessibility.AccessibilityEvent event) {}
        public void onInitializeAccessibilityNodeInfo(View host, android.view.accessibility.AccessibilityNodeInfo info) {}
        public void addExtraDataToAccessibilityNodeInfo(View host, android.view.accessibility.AccessibilityNodeInfo info, String extraDataKey, Bundle arguments) {}
        public boolean onRequestSendAccessibilityEvent(ViewGroup host, View child, android.view.accessibility.AccessibilityEvent event) { return true; }
        public android.view.accessibility.AccessibilityNodeProvider getAccessibilityNodeProvider(View host) { return null; }
        public boolean performAccessibilityAction(View host, int action, Bundle args) { return false; }
    }

    public static class MeasureSpec {
        private static final int MODE_SHIFT = 30;
        private static final int MODE_MASK = 0x3 << MODE_SHIFT;
        public static final int UNSPECIFIED = 0 << MODE_SHIFT;
        public static final int EXACTLY = 1 << MODE_SHIFT;
        public static final int AT_MOST = 2 << MODE_SHIFT;

        public static int makeMeasureSpec(int size, int mode) {
            return (Math.max(0, size) & ~MODE_MASK) | (mode & MODE_MASK);
        }
        public static int getMode(int measureSpec) { return measureSpec & MODE_MASK; }
        public static int getSize(int measureSpec) { return measureSpec & ~MODE_MASK; }
    }

    private static int sNextGeneratedId = 0x00010000;
    public static int generateViewId() { return ++sNextGeneratedId; }

    protected Context mContext;
    ViewParent mParent;
    protected int mID = NO_ID;
    protected int mLeft, mTop, mRight, mBottom;
    protected int mMeasuredWidth, mMeasuredHeight;
    protected Rect mClipBounds;
    protected float mCameraDistance = 8f;
    protected int mPaddingLeft, mPaddingTop, mPaddingRight, mPaddingBottom;
    protected int mScrollX, mScrollY;
    protected int mMinWidth, mMinHeight;
    protected int mVisibility = VISIBLE;
    protected ViewGroup.LayoutParams mLayoutParams;
    protected Drawable mBackground;
    protected Drawable mForeground;
    protected Object mTag;
    protected SparseArray<Object> mKeyedTags;
    protected CharSequence mContentDescription;
    protected boolean mEnabled = true;
    protected boolean mClickable = false;
    protected boolean mLongClickable = false;
    protected boolean mFocusable = false;
    protected boolean mFocused = false;
    protected boolean mPressed = false;
    protected boolean mSelected = false;
    protected boolean mActivated = false;
    protected boolean mWillNotDraw = false;
    protected boolean mAttachedToWindow = false;
    protected boolean mLaidOut = false;
    protected boolean mLayoutRequested = true;
    protected float mAlpha = 1.0f;
    protected float mTranslationX, mTranslationY, mTranslationZ, mElevation;
    protected float mScaleX = 1f, mScaleY = 1f;
    protected float mRotation, mRotationX, mRotationY;
    protected float mPivotX, mPivotY;
    protected boolean mClipToOutline = false;
    protected ViewOutlineProvider mOutlineProvider = ViewOutlineProvider.BACKGROUND;
    protected int mLayerType = LAYER_TYPE_NONE;
    protected int mSystemUiVisibility = 0;
    protected WindowId mWindowId;

    protected OnClickListener mOnClickListener;
    protected OnLongClickListener mOnLongClickListener;
    protected OnTouchListener mOnTouchListener;
    protected OnKeyListener mOnKeyListener;
    protected OnFocusChangeListener mOnFocusChangeListener;
    protected OnApplyWindowInsetsListener mOnApplyWindowInsetsListener;
    protected AccessibilityDelegate mAccessibilityDelegate;
    protected final List<OnAttachStateChangeListener> mAttachListeners = new ArrayList<>();
    protected final List<OnLayoutChangeListener> mLayoutChangeListeners = new ArrayList<>();
    protected ViewTreeObserver mViewTreeObserver;
    protected Handler mHandler;

    public View(Context context) {
        this.mContext = context != null ? context : com.zydra.runtime.ZydraContextImpl.defaultContext();
        this.mHandler = new Handler(Looper.getMainLooper());
    }

    public View(Context context, AttributeSet attrs) { this(context); }
    public View(Context context, AttributeSet attrs, int defStyleAttr) { this(context); }
    public View(Context context, AttributeSet attrs, int defStyleAttr, int defStyleRes) { this(context); }

    public final Context getContext() { return mContext; }
    public Resources getResources() { return mContext.getResources(); }
    public int getId() { return mID; }
    public void setId(int id) { this.mID = id; }
    public final ViewParent getParent() { return mParent; }
    public View getRootView() {
        View cur = this;
        while (cur.mParent instanceof View v) cur = v;
        return cur;
    }

    public ViewTreeObserver getViewTreeObserver() {
        View root = getRootView();
        if (root.mViewTreeObserver == null) root.mViewTreeObserver = new ViewTreeObserver();
        return root.mViewTreeObserver;
    }

    public Handler getHandler() {
        if (mHandler == null) mHandler = new Handler(Looper.getMainLooper());
        return mHandler;
    }

    public boolean post(Runnable action) { return getHandler().post(action); }
    public boolean postDelayed(Runnable action, long delayMillis) { return getHandler().postDelayed(action, delayMillis); }
    public void postOnAnimation(Runnable action) { post(action); }
    public void postOnAnimationDelayed(Runnable action, long delayMillis) { postDelayed(action, delayMillis); }
    public boolean removeCallbacks(Runnable action) { getHandler().removeCallbacks(action); return true; }

    public Object getTag() { return mTag; }
    public void setTag(Object tag) { this.mTag = tag; }
    public Object getTag(int key) { return mKeyedTags != null ? mKeyedTags.get(key) : null; }
    public void setTag(int key, Object tag) {
        if (mKeyedTags == null) mKeyedTags = new SparseArray<>();
        mKeyedTags.put(key, tag);
    }

    public CharSequence getContentDescription() { return mContentDescription; }
    public void setContentDescription(CharSequence desc) { this.mContentDescription = desc; }

    public int getVisibility() { return mVisibility; }
    public void setVisibility(int visibility) {
        if (mVisibility != visibility) {
            mVisibility = visibility;
            requestLayout();
            invalidate();
        }
    }
    public boolean isShown() {
        View v = this;
        while (v != null) {
            if (v.mVisibility != VISIBLE) return false;
            v = (v.mParent instanceof View p) ? p : null;
        }
        return true;
    }

    public boolean isEnabled() { return mEnabled; }
    public void setEnabled(boolean enabled) { mEnabled = enabled; invalidate(); }
    public boolean isClickable() { return mClickable; }
    public void setClickable(boolean clickable) { mClickable = clickable; }
    public boolean isLongClickable() { return mLongClickable; }
    public void setLongClickable(boolean longClickable) { mLongClickable = longClickable; }
    public boolean isFocusable() { return mFocusable; }
    public void setFocusable(boolean focusable) { mFocusable = focusable; }
    public void setFocusable(int focusable) { mFocusable = (focusable != NOT_FOCUSABLE); }
    public int getFocusable() { return mFocusable ? FOCUSABLE : NOT_FOCUSABLE; }
    public void setFocusableInTouchMode(boolean focusable) { mFocusable = focusable; }
    public boolean isFocusableInTouchMode() { return mFocusable; }
    public boolean isFocused() { return mFocused; }
    public boolean hasFocus() { return mFocused; }
    public boolean hasFocusable() { return mFocusable && mVisibility == VISIBLE; }
    public boolean requestFocus() { return requestFocus(FOCUS_DOWN, null); }
    public boolean requestFocus(int direction) { return requestFocus(direction, null); }
    public boolean requestFocus(int direction, Rect previouslyFocusedRect) {
        if (!mFocusable) return false;
        boolean old = mFocused;
        mFocused = true;
        if (!old) {
            onFocusChanged(true, direction, previouslyFocusedRect);
            if (mOnFocusChangeListener != null) mOnFocusChangeListener.onFocusChange(this, true);
        }
        return true;
    }
    public void clearFocus() {
        if (mFocused) {
            mFocused = false;
            onFocusChanged(false, 0, null);
            if (mOnFocusChangeListener != null) mOnFocusChangeListener.onFocusChange(this, false);
        }
    }
    protected void onFocusChanged(boolean gainFocus, int direction, Rect previouslyFocusedRect) {}
    public View findFocus() { return mFocused ? this : null; }
    public boolean isInTouchMode() { return true; }
    public boolean isInEditMode() { return false; }
    public boolean hasWindowFocus() { return mAttachedToWindow; }
    public boolean isAttachedToWindow() { return mAttachedToWindow; }
    public boolean isLaidOut() { return mLaidOut; }
    public int getWindowVisibility() { return mAttachedToWindow ? VISIBLE : GONE; }
    public IBinder getWindowToken() { return new Binder("zydra-window"); }
    public IBinder getApplicationWindowToken() { return getWindowToken(); }
    public Display getDisplay() { return Display.DEFAULT; }

    public void setOnClickListener(OnClickListener l) { mOnClickListener = l; if (l != null) mClickable = true; }
    public void setOnLongClickListener(OnLongClickListener l) { mOnLongClickListener = l; if (l != null) mLongClickable = true; }
    public void setOnTouchListener(OnTouchListener l) { mOnTouchListener = l; }
    public void setOnKeyListener(OnKeyListener l) { mOnKeyListener = l; }
    public void setOnFocusChangeListener(OnFocusChangeListener l) { mOnFocusChangeListener = l; }
    public OnFocusChangeListener getOnFocusChangeListener() { return mOnFocusChangeListener; }
    public void setOnApplyWindowInsetsListener(OnApplyWindowInsetsListener l) { mOnApplyWindowInsetsListener = l; }
    public void setOnDragListener(OnDragListener l) {}
    public void setOnGenericMotionListener(OnGenericMotionListener l) {}
    public void setOnHoverListener(OnHoverListener l) {}
    public void setPointerIcon(PointerIcon pointerIcon) {}
    public android.view.autofill.AutofillId getAutofillId() { return new android.view.autofill.AutofillId(mID); }
    public void setAutofillHints(String... autofillHints) {}
    public boolean startDragAndDrop(android.content.ClipData data, DragShadowBuilder shadowBuilder, Object myLocalState, int flags) { return false; }
    public void setAccessibilityDelegate(AccessibilityDelegate delegate) { mAccessibilityDelegate = delegate; }
    public AccessibilityDelegate getAccessibilityDelegate() { return mAccessibilityDelegate; }
    public void addOnAttachStateChangeListener(OnAttachStateChangeListener l) { if (l != null) mAttachListeners.add(l); }
    public void removeOnAttachStateChangeListener(OnAttachStateChangeListener l) { mAttachListeners.remove(l); }
    public void addOnLayoutChangeListener(OnLayoutChangeListener l) { if (l != null) mLayoutChangeListeners.add(l); }
    public void removeOnLayoutChangeListener(OnLayoutChangeListener l) { mLayoutChangeListeners.remove(l); }

    public void dispatchAttachedToWindow() {
        if (mAttachedToWindow) return;
        mAttachedToWindow = true;
        onAttachedToWindow();
        for (OnAttachStateChangeListener l : new ArrayList<>(mAttachListeners)) {
            l.onViewAttachedToWindow(this);
        }
    }

    public void dispatchDetachedFromWindow() {
        if (!mAttachedToWindow) return;
        mAttachedToWindow = false;
        onDetachedFromWindow();
        for (OnAttachStateChangeListener l : new ArrayList<>(mAttachListeners)) {
            l.onViewDetachedFromWindow(this);
        }
    }

    protected void onAttachedToWindow() {}
    protected void onDetachedFromWindow() {}

    public ViewGroup.LayoutParams getLayoutParams() { return mLayoutParams; }
    public void setLayoutParams(ViewGroup.LayoutParams params) { this.mLayoutParams = params; requestLayout(); }

    public int getLeft() { return mLeft; }
    public int getTop() { return mTop; }
    public int getRight() { return mRight; }
    public int getBottom() { return mBottom; }
    public void setLeft(int left) { mLeft = left; }
    public void setTop(int top) { mTop = top; }
    public void setRight(int right) { mRight = right; }
    public void setBottom(int bottom) { mBottom = bottom; }
    public void setLeftTopRightBottom(int left, int top, int right, int bottom) {
        mLeft = left; mTop = top; mRight = right; mBottom = bottom;
    }
    public void offsetLeftAndRight(int offset) { mLeft += offset; mRight += offset; invalidate(); }
    public void offsetTopAndBottom(int offset) { mTop += offset; mBottom += offset; invalidate(); }
    public void setClipBounds(Rect clipBounds) { mClipBounds = clipBounds != null ? new Rect(clipBounds) : null; invalidate(); }
    public Rect getClipBounds() { return mClipBounds != null ? new Rect(mClipBounds) : null; }
    public boolean getClipBounds(Rect outRect) {
        if (mClipBounds == null) return false;
        if (outRect != null) outRect.set(mClipBounds);
        return true;
    }
    public void setCameraDistance(float distance) { mCameraDistance = distance; }
    public float getCameraDistance() { return mCameraDistance; }
    public void setOutlineAmbientShadowColor(int color) {}
    public void setOutlineSpotShadowColor(int color) {}
    public void setRenderEffect(android.graphics.RenderEffect renderEffect) {}
    public long getDrawingTime() { return SystemClock.uptimeMillis(); }
    public int getWidth() { return Math.max(0, mRight - mLeft); }
    public int getHeight() { return Math.max(0, mBottom - mTop); }
    public int getMeasuredWidth() { return mMeasuredWidth; }
    public int getMeasuredHeight() { return mMeasuredHeight; }
    public int getMeasuredWidthAndState() { return mMeasuredWidth; }
    public int getMeasuredHeightAndState() { return mMeasuredHeight; }
    public int getMeasuredState() { return 0; }
    public int getBaseline() { return -1; }
    public int getMinimumWidth() { return mMinWidth; }
    public int getMinimumHeight() { return mMinHeight; }
    public void setMinimumWidth(int minWidth) { mMinWidth = minWidth; }
    public void setMinimumHeight(int minHeight) { mMinHeight = minHeight; }

    public void setPadding(int left, int top, int right, int bottom) {
        mPaddingLeft = left; mPaddingTop = top; mPaddingRight = right; mPaddingBottom = bottom;
        requestLayout();
    }
    public void setPaddingRelative(int start, int top, int end, int bottom) { setPadding(start, top, end, bottom); }
    public int getPaddingLeft() { return mPaddingLeft; }
    public int getPaddingTop() { return mPaddingTop; }
    public int getPaddingRight() { return mPaddingRight; }
    public int getPaddingBottom() { return mPaddingBottom; }
    public int getPaddingStart() { return mPaddingLeft; }
    public int getPaddingEnd() { return mPaddingRight; }

    public int getScrollX() { return mScrollX; }
    public int getScrollY() { return mScrollY; }
    public void scrollTo(int x, int y) { mScrollX = x; mScrollY = y; invalidate(); }
    public void scrollBy(int x, int y) { scrollTo(mScrollX + x, mScrollY + y); }
    public boolean canScrollHorizontally(int direction) { return false; }
    public boolean canScrollVertically(int direction) { return false; }

    public Drawable getBackground() { return mBackground; }
    public void setBackground(Drawable background) {
        this.mBackground = background;
        if (background != null) background.setCallback(this);
        invalidate();
    }
    public void setBackgroundDrawable(Drawable background) { setBackground(background); }
    public void setBackgroundColor(int color) { setBackground(new ColorDrawable(color)); }
    public void setBackgroundResource(int resid) { setBackground(resid != 0 ? getResources().getDrawable(resid) : null); }
    public Drawable getForeground() { return mForeground; }
    public void setForeground(Drawable foreground) { this.mForeground = foreground; invalidate(); }

    public float getAlpha() { return mAlpha; }
    public void setAlpha(float alpha) { this.mAlpha = alpha; invalidate(); }
    public float getTranslationX() { return mTranslationX; }
    public void setTranslationX(float tx) { this.mTranslationX = tx; invalidate(); }
    public float getTranslationY() { return mTranslationY; }
    public void setTranslationY(float ty) { this.mTranslationY = ty; invalidate(); }
    public float getTranslationZ() { return mTranslationZ; }
    public void setTranslationZ(float tz) { this.mTranslationZ = tz; invalidate(); }
    public float getElevation() { return mElevation; }
    public void setElevation(float elevation) { this.mElevation = elevation; invalidate(); }
    public float getZ() { return mElevation + mTranslationZ; }
    public void setZ(float z) { mTranslationZ = z - mElevation; invalidate(); }
    public float getScaleX() { return mScaleX; }
    public void setScaleX(float sx) { this.mScaleX = sx; invalidate(); }
    public float getScaleY() { return mScaleY; }
    public void setScaleY(float sy) { this.mScaleY = sy; invalidate(); }
    public float getRotation() { return mRotation; }
    public void setRotation(float rot) { this.mRotation = rot; invalidate(); }
    public float getRotationX() { return mRotationX; }
    public void setRotationX(float rot) { this.mRotationX = rot; }
    public float getRotationY() { return mRotationY; }
    public void setRotationY(float rot) { this.mRotationY = rot; }
    public float getPivotX() { return mPivotX; }
    public void setPivotX(float px) { this.mPivotX = px; }
    public float getPivotY() { return mPivotY; }
    public void setPivotY(float py) { this.mPivotY = py; }
    public float getX() { return mLeft + mTranslationX; }
    public float getY() { return mTop + mTranslationY; }
    public void setX(float x) { setTranslationX(x - mLeft); }
    public void setY(float y) { setTranslationY(y - mTop); }
    public Matrix getMatrix() {
        Matrix m = new Matrix();
        m.postTranslate(-mPivotX, -mPivotY);
        m.postScale(mScaleX, mScaleY);
        m.postRotate(mRotation);
        m.postTranslate(mPivotX + mTranslationX, mPivotY + mTranslationY);
        return m;
    }

    public void setClipToOutline(boolean clipToOutline) { mClipToOutline = clipToOutline; }
    public boolean getClipToOutline() { return mClipToOutline; }
    public void setOutlineProvider(ViewOutlineProvider provider) { mOutlineProvider = provider; }
    public ViewOutlineProvider getOutlineProvider() { return mOutlineProvider; }
    public void invalidateOutline() {}
    public void setLayerType(int layerType, Paint paint) { mLayerType = layerType; }
    public int getLayerType() { return mLayerType; }
    public boolean isHardwareAccelerated() { return false; }
    public boolean willNotDraw() { return mWillNotDraw; }
    public void setWillNotDraw(boolean willNotDraw) { this.mWillNotDraw = willNotDraw; }
    public int getLayoutDirection() { return LAYOUT_DIRECTION_LTR; }
    public void setLayoutDirection(int layoutDirection) {}
    public int getSystemUiVisibility() { return mSystemUiVisibility; }
    public void setSystemUiVisibility(int visibility) { mSystemUiVisibility = visibility; }
    public void setImportantForAccessibility(int mode) {}
    public int getImportantForAccessibility() { return IMPORTANT_FOR_ACCESSIBILITY_AUTO; }
    public void setImportantForAutofill(int mode) {}
    public int getImportantForAutofill() { return IMPORTANT_FOR_AUTOFILL_AUTO; }
    public void setImportantForContentCapture(int mode) {}
    public int getImportantForContentCapture() { return 0; }
    public android.view.contentcapture.ContentCaptureSession getContentCaptureSession() { return null; }
    public void setContentCaptureSession(android.view.contentcapture.ContentCaptureSession session) {}
    public void setViewTranslationCallback(android.view.translation.ViewTranslationCallback callback) {}
    public void clearViewTranslationCallback() {}
    public void setForceDarkAllowed(boolean allow) {}
    public void setDefaultFocusHighlightEnabled(boolean enabled) {}
    public void setKeepScreenOn(boolean keepScreenOn) {}
    public void setSaveEnabled(boolean enabled) {}
    public void setOverScrollMode(int overScrollMode) {}
    public void setHorizontalScrollBarEnabled(boolean enabled) {}
    public void setVerticalScrollBarEnabled(boolean enabled) {}
    public void setFitsSystemWindows(boolean fitSystemWindows) {}
    public void setPressed(boolean pressed) { mPressed = pressed; }
    public boolean isPressed() { return mPressed; }
    public void setSelected(boolean selected) { mSelected = selected; }
    public boolean isSelected() { return mSelected; }
    public void setActivated(boolean activated) { mActivated = activated; }
    public boolean isActivated() { return mActivated; }
    public boolean performHapticFeedback(int feedbackConstant) { return true; }
    public void playSoundEffect(int soundConstant) {}

    public void getLocationOnScreen(int[] outLocation) {
        if (outLocation == null || outLocation.length < 2) return;
        int x = 0, y = 0;
        View cur = this;
        while (cur != null) {
            x += Math.round(cur.mLeft + cur.mTranslationX);
            y += Math.round(cur.mTop + cur.mTranslationY);
            if (cur.mParent instanceof View p) {
                x -= p.mScrollX;
                y -= p.mScrollY;
                cur = p;
            } else {
                break;
            }
        }
        outLocation[0] = x;
        outLocation[1] = y;
    }

    public void getLocationInWindow(int[] outLocation) { getLocationOnScreen(outLocation); }

    public void getWindowVisibleDisplayFrame(Rect outRect) {
        if (outRect == null) return;
        DisplayMetrics dm = getResources().getDisplayMetrics();
        outRect.set(0, 0, dm.widthPixels, dm.heightPixels);
    }

    public boolean getGlobalVisibleRect(Rect r) { return getGlobalVisibleRect(r, null); }
    public boolean getGlobalVisibleRect(Rect r, Point globalOffset) {
        int[] loc = new int[2];
        getLocationOnScreen(loc);
        if (r != null) r.set(loc[0], loc[1], loc[0] + getWidth(), loc[1] + getHeight());
        if (globalOffset != null) globalOffset.set(loc[0], loc[1]);
        return getWidth() > 0 && getHeight() > 0;
    }

    public WindowInsets getRootWindowInsets() { return new WindowInsets(); }
    public WindowInsets dispatchApplyWindowInsets(WindowInsets insets) {
        if (mOnApplyWindowInsetsListener != null) {
            return mOnApplyWindowInsetsListener.onApplyWindowInsets(this, insets);
        }
        return onApplyWindowInsets(insets);
    }
    public WindowInsets onApplyWindowInsets(WindowInsets insets) { return insets; }
    public void requestApplyInsets() {
        dispatchApplyWindowInsets(new WindowInsets());
    }

    public static int resolveSize(int size, int measureSpec) {
        int mode = MeasureSpec.getMode(measureSpec);
        int specSize = MeasureSpec.getSize(measureSpec);
        return switch (mode) {
            case MeasureSpec.EXACTLY -> specSize;
            case MeasureSpec.AT_MOST -> Math.min(size, specSize);
            default -> size;
        };
    }

    public static int resolveSizeAndState(int size, int measureSpec, int childMeasuredState) {
        return resolveSize(size, measureSpec);
    }

    public static int getDefaultSize(int size, int measureSpec) {
        int mode = MeasureSpec.getMode(measureSpec);
        int specSize = MeasureSpec.getSize(measureSpec);
        return (mode == MeasureSpec.AT_MOST || mode == MeasureSpec.EXACTLY) ? specSize : size;
    }

    public final void measure(int widthMeasureSpec, int heightMeasureSpec) {
        onMeasure(widthMeasureSpec, heightMeasureSpec);
    }

    protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
        setMeasuredDimension(
                getDefaultSize(mMinWidth, widthMeasureSpec),
                getDefaultSize(mMinHeight, heightMeasureSpec));
    }

    protected final void setMeasuredDimension(int measuredWidth, int measuredHeight) {
        this.mMeasuredWidth = Math.max(0, measuredWidth);
        this.mMeasuredHeight = Math.max(0, measuredHeight);
    }

    public void layout(int l, int t, int r, int b) {
        int oldL = mLeft, oldT = mTop, oldR = mRight, oldB = mBottom;
        boolean changed = (l != oldL || t != oldT || r != oldR || b != oldB);
        mLeft = l; mTop = t; mRight = r; mBottom = b;
        mLaidOut = true;
        mLayoutRequested = false;
        if (changed) {
            onSizeChanged(getWidth(), getHeight(), Math.max(0, oldR - oldL), Math.max(0, oldB - oldT));
        }
        onLayout(changed, l, t, r, b);
        for (OnLayoutChangeListener listener : new ArrayList<>(mLayoutChangeListeners)) {
            listener.onLayoutChange(this, l, t, r, b, oldL, oldT, oldR, oldB);
        }
    }

    protected void onSizeChanged(int w, int h, int oldw, int oldh) {}
    protected void onLayout(boolean changed, int left, int top, int right, int bottom) {}

    public void requestLayout() {
        mLayoutRequested = true;
        if (mParent != null) mParent.requestLayout();
        com.zydra.runtime.ZydraRuntimeBridge b = com.zydra.runtime.ZydraRuntimeBridge.get();
        if (b != null) b.markDirty();
    }

    public boolean isLayoutRequested() { return mLayoutRequested; }
    public void forceLayout() { mLayoutRequested = true; }

    public void invalidate() {
        com.zydra.runtime.ZydraRuntimeBridge b = com.zydra.runtime.ZydraRuntimeBridge.get();
        if (b != null) b.markDirty();
        if (mParent != null) mParent.onDescendantInvalidated(this, this);
    }
    public void invalidate(Rect dirty) { invalidate(); }
    public void invalidate(int l, int t, int r, int b) { invalidate(); }
    public void postInvalidate() { invalidate(); }
    public void postInvalidateOnAnimation() { invalidate(); }

    public void draw(Canvas canvas) {
        if (mVisibility != VISIBLE || canvas == null || mAlpha <= 0f) return;
        int save = canvas.save();
        if (mClipBounds != null) {
            canvas.clipRect(mClipBounds);
        }
        if (mBackground != null) {
            mBackground.setBounds(0, 0, getWidth(), getHeight());
            mBackground.draw(canvas);
        }
        if (!mWillNotDraw) {
            onDraw(canvas);
        }
        dispatchDraw(canvas);
        if (mForeground != null) {
            mForeground.setBounds(0, 0, getWidth(), getHeight());
            mForeground.draw(canvas);
        }
        canvas.restoreToCount(save);
    }

    protected void onDraw(Canvas canvas) {}
    protected void dispatchDraw(Canvas canvas) {}

    public boolean dispatchTouchEvent(MotionEvent event) {
        if (!mEnabled || mVisibility != VISIBLE) return false;
        if (mOnTouchListener != null && mOnTouchListener.onTouch(this, event)) {
            return true;
        }
        return onTouchEvent(event);
    }

    public boolean onTouchEvent(MotionEvent event) {
        if (!mEnabled) return false;
        if (mClickable || mLongClickable) {
            if (event.getActionMasked() == MotionEvent.ACTION_DOWN) {
                mPressed = true;
                invalidate();
                return true;
            } else if (event.getActionMasked() == MotionEvent.ACTION_UP) {
                mPressed = false;
                performClick();
                invalidate();
                return true;
            } else if (event.getActionMasked() == MotionEvent.ACTION_CANCEL) {
                mPressed = false;
                invalidate();
                return true;
            }
            return true;
        }
        return false;
    }

    public boolean performClick() {
        if (mOnClickListener != null) {
            mOnClickListener.onClick(this);
            return true;
        }
        return false;
    }

    public boolean performLongClick() {
        return mOnLongClickListener != null && mOnLongClickListener.onLongClick(this);
    }

    public boolean dispatchKeyEvent(KeyEvent event) {
        if (mOnKeyListener != null && mOnKeyListener.onKey(this, event.getKeyCode(), event)) return true;
        if (event.getAction() == KeyEvent.ACTION_DOWN) return onKeyDown(event.getKeyCode(), event);
        if (event.getAction() == KeyEvent.ACTION_UP) return onKeyUp(event.getKeyCode(), event);
        return false;
    }

    public boolean dispatchGenericMotionEvent(MotionEvent event) { return false; }

    @SuppressWarnings("unchecked")
    public <T extends View> T findViewById(int id) {
        if (id == NO_ID) return null;
        return (mID == id) ? (T) this : null;
    }

    @SuppressWarnings("unchecked")
    public <T extends View> T findViewWithTag(Object tag) {
        if (tag == null) return null;
        return tag.equals(mTag) ? (T) this : null;
    }

    @Override public void invalidateDrawable(Drawable who) { invalidate(); }
    @Override public void scheduleDrawable(Drawable who, Runnable what, long when) { postDelayed(what, Math.max(0, when - SystemClock.uptimeMillis())); }
    @Override public void unscheduleDrawable(Drawable who, Runnable what) { removeCallbacks(what); }

    @Override public boolean onKeyDown(int keyCode, KeyEvent event) { return false; }
    @Override public boolean onKeyLongPress(int keyCode, KeyEvent event) { return false; }
    @Override public boolean onKeyUp(int keyCode, KeyEvent event) { return false; }
    @Override public boolean onKeyMultiple(int keyCode, int count, KeyEvent event) { return false; }

    private WindowInsetsAnimation.Callback mWindowInsetsAnimationCallback;
    public void setWindowInsetsAnimationCallback(WindowInsetsAnimation.Callback callback) {
        this.mWindowInsetsAnimationCallback = callback;
    }
    public WindowInsetsAnimation.Callback getWindowInsetsAnimationCallback() {
        return mWindowInsetsAnimationCallback;
    }

    public void transformMatrixToGlobal(Matrix matrix) {
        if (matrix == null) return;
        int[] loc = new int[2];
        getLocationInWindow(loc);
        matrix.postTranslate(loc[0], loc[1]);
    }

    public void transformMatrixToLocal(Matrix matrix) {
        if (matrix == null) return;
        int[] loc = new int[2];
        getLocationInWindow(loc);
        matrix.postTranslate(-loc[0], -loc[1]);
    }

    public android.view.inputmethod.InputConnection onCreateInputConnection(android.view.inputmethod.EditorInfo outAttrs) {
        return null;
    }

    public boolean onCheckIsTextEditor() {
        return false;
    }

    public WindowInsetsController getWindowInsetsController() {
        return WindowInsetsController.createDefault();
    }

    public boolean requestRectangleOnScreen(Rect rectangle) {
        return requestRectangleOnScreen(rectangle, false);
    }

    public boolean requestRectangleOnScreen(Rect rectangle, boolean immediate) {
        return false;
    }
}

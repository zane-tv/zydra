// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics.drawable;

import android.content.res.ColorStateList;
import android.graphics.*;

public abstract class Drawable {
    public interface Callback {
        void invalidateDrawable(Drawable who);
        void scheduleDrawable(Drawable who, Runnable what, long when);
        void unscheduleDrawable(Drawable who, Runnable what);
    }

    public abstract static class ConstantState {
        public abstract Drawable newDrawable();
        public Drawable newDrawable(android.content.res.Resources res) { return newDrawable(); }
        public abstract int getChangingConfigurations();
    }

    private final Rect mBounds = new Rect();
    private int[] mStateSet = android.util.StateSet.WILD_CARD;
    private int mLevel = 0;
    private boolean mVisible = true;
    private Callback mCallback;

    public abstract void draw(Canvas canvas);
    public abstract void setAlpha(int alpha);
    public abstract void setColorFilter(ColorFilter colorFilter);
    public int getOpacity() { return PixelFormat.TRANSLUCENT; }

    public void setBounds(int left, int top, int right, int bottom) {
        mBounds.set(left, top, right, bottom);
        onBoundsChange(mBounds);
    }
    public void setBounds(Rect bounds) {
        if (bounds != null) setBounds(bounds.left, bounds.top, bounds.right, bounds.bottom);
    }
    public final Rect getBounds() { return mBounds; }
    public final Rect copyBounds() { return new Rect(mBounds); }
    protected void onBoundsChange(Rect bounds) {}

    public int getIntrinsicWidth() { return -1; }
    public int getIntrinsicHeight() { return -1; }
    public int getMinimumWidth() { return Math.max(0, getIntrinsicWidth()); }
    public int getMinimumHeight() { return Math.max(0, getIntrinsicHeight()); }
    public boolean getPadding(Rect padding) {
        if (padding != null) padding.set(0, 0, 0, 0);
        return false;
    }

    public void setCallback(Callback cb) { mCallback = cb; }
    public Callback getCallback() { return mCallback; }
    public void invalidateSelf() { if (mCallback != null) mCallback.invalidateDrawable(this); }
    public boolean setState(int[] stateSet) { mStateSet = stateSet != null ? stateSet : android.util.StateSet.WILD_CARD; return onStateChange(mStateSet); }
    public int[] getState() { return mStateSet; }
    protected boolean onStateChange(int[] state) { return false; }
    public boolean isStateful() { return false; }
    public boolean setLevel(int level) { mLevel = level; return onLevelChange(level); }
    public int getLevel() { return mLevel; }
    protected boolean onLevelChange(int level) { return false; }
    public boolean setVisible(boolean visible, boolean restart) { boolean changed = mVisible != visible; mVisible = visible; return changed; }
    public final boolean isVisible() { return mVisible; }
    public Drawable mutate() { return this; }
    public void setTint(int tintColor) {}
    public void setTintList(ColorStateList tint) {}
    public void setTintMode(PorterDuff.Mode tintMode) {}
    public void setHotspot(float x, float y) {}
    public void setHotspotBounds(int left, int top, int right, int bottom) {}
    public void getHotspotBounds(Rect outRect) { if (outRect != null) outRect.set(mBounds); }
    public Rect getDirtyBounds() { return getBounds(); }
    public void jumpToCurrentState() {}
    public int getAlpha() { return 255; }
    public ConstantState getConstantState() { return null; }
    public void getOutline(Outline outline) {
        if (outline != null) outline.setRect(mBounds);
    }
}

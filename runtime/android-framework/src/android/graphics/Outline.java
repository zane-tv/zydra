// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics;

public final class Outline {
    public float mAlpha = 1f;
    public float mRadius = 0f;
    public final Rect mRect = new Rect();
    public Path mPath;

    public Outline() {}
    public Outline(Outline src) { set(src); }
    public void setEmpty() { mRect.setEmpty(); mPath = null; mRadius = 0f; }
    public boolean isEmpty() { return mRect.isEmpty() && mPath == null; }
    public boolean canClip() { return !isEmpty(); }
    public void setAlpha(float alpha) { mAlpha = alpha; }
    public float getAlpha() { return mAlpha; }
    public void set(Outline src) {
        if (src == null) return;
        mAlpha = src.mAlpha; mRadius = src.mRadius; mRect.set(src.mRect);
        mPath = src.mPath != null ? new Path(src.mPath) : null;
    }
    public void setRect(int left, int top, int right, int bottom) { setRoundRect(left, top, right, bottom, 0f); }
    public void setRect(Rect rect) { if (rect != null) setRect(rect.left, rect.top, rect.right, rect.bottom); }
    public void setRoundRect(int left, int top, int right, int bottom, float radius) {
        mRect.set(left, top, right, bottom); mRadius = radius; mPath = null;
    }
    public void setRoundRect(Rect rect, float radius) { if (rect != null) setRoundRect(rect.left, rect.top, rect.right, rect.bottom, radius); }
    public void setOval(int left, int top, int right, int bottom) {
        mRect.set(left, top, right, bottom); mRadius = Math.min(right - left, bottom - top) * 0.5f;
    }
    public void setOval(Rect rect) { if (rect != null) setOval(rect.left, rect.top, rect.right, rect.bottom); }
    public void setPath(Path path) { this.mPath = path != null ? new Path(path) : null; }
    public void setConvexPath(Path path) { setPath(path); }
    public void offset(int dx, int dy) { mRect.offset(dx, dy); if (mPath != null) mPath.offset(dx, dy); }
}

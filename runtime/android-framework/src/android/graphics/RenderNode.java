// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics;

public final class RenderNode {
    private final String name;
    private int left, top, right, bottom;
    private float alpha = 1f;
    private float translationX, translationY, translationZ;
    private float scaleX = 1f, scaleY = 1f;
    private float rotationZ, rotationX, rotationY;
    private float pivotX, pivotY;
    private boolean pivotExplicit = false;
    private float elevation;
    private boolean clipToBounds = false;
    private boolean clipToOutline = false;
    private Outline outline;
    private Bitmap backing;
    private boolean hasDisplayList = false;

    public RenderNode(String name) { this.name = name != null ? name : "RenderNode"; }

    public RecordingCanvas beginRecording(int width, int height) {
        int w = Math.max(1, width);
        int h = Math.max(1, height);
        backing = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888);
        return new RecordingCanvas(backing);
    }

    public RecordingCanvas beginRecording() {
        return beginRecording(Math.max(1, getWidth()), Math.max(1, getHeight()));
    }

    public void endRecording() { hasDisplayList = (backing != null); }
    public void discardDisplayList() { hasDisplayList = false; backing = null; }
    public boolean hasDisplayList() { return hasDisplayList && backing != null; }

    public boolean setPosition(int left, int top, int right, int bottom) {
        this.left = left; this.top = top; this.right = right; this.bottom = bottom;
        return true;
    }
    public boolean setPosition(Rect position) {
        return position != null && setPosition(position.left, position.top, position.right, position.bottom);
    }
    public int getLeft() { return left; }
    public int getTop() { return top; }
    public int getRight() { return right; }
    public int getBottom() { return bottom; }
    public int getWidth() { return Math.max(0, right - left); }
    public int getHeight() { return Math.max(0, bottom - top); }

    public boolean offsetLeftAndRight(int offset) { left += offset; right += offset; return true; }
    public boolean offsetTopAndBottom(int offset) { top += offset; bottom += offset; return true; }
    public boolean setAlpha(float alpha) { this.alpha = alpha; return true; }
    public float getAlpha() { return alpha; }
    public boolean setTranslationX(float tx) { this.translationX = tx; return true; }
    public float getTranslationX() { return translationX; }
    public boolean setTranslationY(float ty) { this.translationY = ty; return true; }
    public float getTranslationY() { return translationY; }
    public boolean setTranslationZ(float tz) { this.translationZ = tz; return true; }
    public float getTranslationZ() { return translationZ; }
    public boolean setElevation(float elevation) { this.elevation = elevation; return true; }
    public float getElevation() { return elevation; }
    public boolean setScaleX(float sx) { this.scaleX = sx; return true; }
    public float getScaleX() { return scaleX; }
    public boolean setScaleY(float sy) { this.scaleY = sy; return true; }
    public float getScaleY() { return scaleY; }
    public boolean setRotationZ(float rot) { this.rotationZ = rot; return true; }
    public float getRotationZ() { return rotationZ; }
    public boolean setRotationX(float rot) { this.rotationX = rot; return true; }
    public float getRotationX() { return rotationX; }
    public boolean setRotationY(float rot) { this.rotationY = rot; return true; }
    public float getRotationY() { return rotationY; }
    public boolean setPivotX(float px) { this.pivotX = px; this.pivotExplicit = true; return true; }
    public float getPivotX() { return pivotExplicit ? pivotX : getWidth() * 0.5f; }
    public boolean setPivotY(float py) { this.pivotY = py; this.pivotExplicit = true; return true; }
    public float getPivotY() { return pivotExplicit ? pivotY : getHeight() * 0.5f; }
    public boolean resetPivot() { this.pivotExplicit = false; return true; }
    public boolean setCameraDistance(float distance) { return true; }
    public float getCameraDistance() { return 8f; }
    public boolean setClipToBounds(boolean clip) { this.clipToBounds = clip; return true; }
    public boolean getClipToBounds() { return clipToBounds; }
    public boolean setClipToOutline(boolean clip) { this.clipToOutline = clip; return true; }
    public boolean getClipToOutline() { return clipToOutline; }
    public boolean setOutline(Outline outline) { this.outline = outline != null ? new Outline(outline) : null; return true; }
    public boolean setHasOverlappingRendering(boolean hasOverlappingRendering) { return true; }
    public boolean setUseCompositingLayer(boolean forceToLayer, Paint paint) { return true; }
    public boolean setAmbientShadowColor(int color) { return true; }
    public boolean setSpotShadowColor(int color) { return true; }
    public boolean setRenderEffect(Object renderEffect) { return true; }
    public void getMatrix(Matrix outMatrix) {
        if (outMatrix == null) return;
        outMatrix.reset();
        float px = getPivotX(), py = getPivotY();
        outMatrix.postTranslate(-px, -py);
        outMatrix.postScale(scaleX, scaleY);
        outMatrix.postRotate(rotationZ);
        outMatrix.postTranslate(px + translationX, py + translationY);
    }

    void drawOnto(Canvas target) {
        if (backing == null || alpha <= 0f) return;
        target.save();
        target.translate(left + translationX, top + translationY);
        float px = getPivotX(), py = getPivotY();
        if (scaleX != 1f || scaleY != 1f || rotationZ != 0f) {
            target.translate(px, py);
            if (rotationZ != 0f) target.rotate(rotationZ);
            if (scaleX != 1f || scaleY != 1f) target.scale(scaleX, scaleY);
            target.translate(-px, -py);
        }
        if (clipToBounds && getWidth() > 0 && getHeight() > 0) {
            target.clipRect(0, 0, getWidth(), getHeight());
        }
        if (clipToOutline && outline != null && !outline.isEmpty()) {
            if (outline.mPath != null) {
                target.clipPath(outline.mPath);
            } else if (outline.mRadius > 0f) {
                Path p = new Path();
                p.addRoundRect(outline.mRect.left, outline.mRect.top, outline.mRect.right, outline.mRect.bottom,
                        outline.mRadius, outline.mRadius, Path.Direction.CW);
                target.clipPath(p);
            } else {
                target.clipRect(outline.mRect);
            }
        }
        Paint paint = new Paint();
        paint.setAlpha(Math.round(Math.max(0f, Math.min(1f, alpha)) * 255f));
        target.drawBitmap(backing, 0, 0, paint);
        target.restore();
    }
}

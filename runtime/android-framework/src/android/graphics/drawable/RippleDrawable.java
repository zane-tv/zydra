// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics.drawable;

import android.content.res.ColorStateList;
import android.graphics.Canvas;
import android.graphics.Rect;

public class RippleDrawable extends LayerDrawable {
    public static final int RADIUS_AUTO = -1;

    private ColorStateList color;
    private int radius = RADIUS_AUTO;
    private float hotspotX, hotspotY;

    public RippleDrawable(ColorStateList color, Drawable content, Drawable mask) {
        super(content != null ? new Drawable[] { content } : new Drawable[0]);
        this.color = color;
    }

    public void setColor(ColorStateList color) {
        this.color = color;
        invalidateSelf();
    }

    public void setRadius(int radius) {
        this.radius = radius;
    }

    public int getRadius() { return radius; }

    public void setHotspot(float x, float y) {
        this.hotspotX = x;
        this.hotspotY = y;
    }

    public void setHotspotBounds(int left, int top, int right, int bottom) {
        setBounds(left, top, right, bottom);
    }

    public void getHotspotBounds(Rect outRect) {
        if (outRect != null) outRect.set(getBounds());
    }

    @Override
    public boolean isStateful() { return true; }

    @Override
    public void jumpToCurrentState() {}

    @Override
    public Rect getDirtyBounds() { return getBounds(); }

    @Override
    public void draw(Canvas canvas) {
        super.draw(canvas);
    }
}

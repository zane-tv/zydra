// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics.drawable;

import android.graphics.Canvas;
import android.graphics.ColorFilter;
import android.graphics.Rect;
import java.util.*;

public class LayerDrawable extends Drawable implements Drawable.Callback {
    private final List<Drawable> layers = new ArrayList<>();

    public LayerDrawable(Drawable[] layers) {
        if (layers != null) {
            for (Drawable d : layers) {
                this.layers.add(d);
                if (d != null) d.setCallback(this);
            }
        }
    }

    public int getNumberOfLayers() { return layers.size(); }

    public Drawable getDrawable(int index) {
        return index >= 0 && index < layers.size() ? layers.get(index) : null;
    }

    public void setDrawable(int index, Drawable drawable) {
        if (index >= 0 && index < layers.size()) {
            layers.set(index, drawable);
            if (drawable != null) drawable.setCallback(this);
        }
    }

    @Override
    protected void onBoundsChange(Rect bounds) {
        for (Drawable d : layers) {
            if (d != null) d.setBounds(bounds);
        }
    }

    @Override
    public void draw(Canvas canvas) {
        for (Drawable d : layers) {
            if (d != null) d.draw(canvas);
        }
    }

    @Override
    public void setAlpha(int alpha) {
        for (Drawable d : layers) {
            if (d != null) d.setAlpha(alpha);
        }
    }

    @Override
    public void setColorFilter(ColorFilter cf) {
        for (Drawable d : layers) {
            if (d != null) d.setColorFilter(cf);
        }
    }

    @Override public void invalidateDrawable(Drawable who) { invalidateSelf(); }
    @Override public void scheduleDrawable(Drawable who, Runnable what, long when) {}
    @Override public void unscheduleDrawable(Drawable who, Runnable what) {}
}

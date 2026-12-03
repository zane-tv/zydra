// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics.drawable;

import android.graphics.*;

public class ColorDrawable extends Drawable {
    private int color;
    private int alpha = 255;
    private final Paint paint = new Paint();

    public ColorDrawable() { this(0); }
    public ColorDrawable(int color) { this.color = color; }

    public int getColor() { return color; }
    public void setColor(int color) { this.color = color; invalidateSelf(); }

    @Override
    public void draw(Canvas canvas) {
        if (Color.alpha(color) == 0 || alpha == 0) return;
        paint.setColor(color);
        if (alpha < 255) {
            paint.setAlpha((Color.alpha(color) * alpha) / 255);
        }
        canvas.drawRect(getBounds(), paint);
    }
    @Override public void setAlpha(int alpha) { this.alpha = alpha; }
    @Override public int getAlpha() { return alpha; }
    @Override public void setColorFilter(ColorFilter colorFilter) { paint.setColorFilter(colorFilter); }
}

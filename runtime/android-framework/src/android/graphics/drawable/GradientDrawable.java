// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics.drawable;

import android.content.res.ColorStateList;
import android.graphics.*;

public class GradientDrawable extends Drawable {
    public static final int RECTANGLE = 0;
    public static final int OVAL = 1;
    public static final int LINE = 2;
    public static final int RING = 3;

    public enum Orientation { TOP_BOTTOM, TR_BL, RIGHT_LEFT, BR_TL, BOTTOM_TOP, BL_TR, LEFT_RIGHT, TL_BR }

    private int shape = RECTANGLE;
    private int fillColor = 0;
    private float cornerRadius = 0f;
    private int strokeWidth = 0;
    private int strokeColor = 0;
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);

    public GradientDrawable() {}
    public GradientDrawable(Orientation orientation, int[] colors) {
        if (colors != null && colors.length > 0) this.fillColor = colors[0];
    }

    public void setShape(int shape) { this.shape = shape; }
    public void setColor(int argb) { this.fillColor = argb; }
    public void setColor(ColorStateList colorStateList) {
        if (colorStateList != null) this.fillColor = colorStateList.getDefaultColor();
    }
    public void setCornerRadius(float radius) { this.cornerRadius = radius; }
    public void setCornerRadii(float[] radii) {
        if (radii != null && radii.length > 0) this.cornerRadius = radii[0];
    }
    public void setStroke(int width, int color) { this.strokeWidth = width; this.strokeColor = color; }
    public void setStroke(int width, ColorStateList colorStateList) {
        this.strokeWidth = width;
        this.strokeColor = colorStateList != null ? colorStateList.getDefaultColor() : 0;
    }

    @Override
    public void draw(Canvas canvas) {
        Rect b = getBounds();
        if (b.isEmpty()) return;
        RectF rf = new RectF(b);
        if (Color.alpha(fillColor) > 0) {
            paint.setStyle(Paint.Style.FILL);
            paint.setColor(fillColor);
            if (shape == OVAL) canvas.drawOval(rf, paint);
            else if (cornerRadius > 0f) canvas.drawRoundRect(rf, cornerRadius, cornerRadius, paint);
            else canvas.drawRect(rf, paint);
        }
        if (strokeWidth > 0 && Color.alpha(strokeColor) > 0) {
            paint.setStyle(Paint.Style.STROKE);
            paint.setStrokeWidth(strokeWidth);
            paint.setColor(strokeColor);
            if (shape == OVAL) canvas.drawOval(rf, paint);
            else if (cornerRadius > 0f) canvas.drawRoundRect(rf, cornerRadius, cornerRadius, paint);
            else canvas.drawRect(rf, paint);
        }
    }
    @Override public void setAlpha(int alpha) { paint.setAlpha(alpha); }
    @Override public void setColorFilter(ColorFilter colorFilter) { paint.setColorFilter(colorFilter); }
}

// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics;

import java.awt.MultipleGradientPaint;
import java.awt.RadialGradientPaint;

public class RadialGradient extends Shader {
    private final float cx, cy, radius;
    private final int[] colors;
    private final float[] stops;
    private final TileMode tile;

    public RadialGradient(float centerX, float centerY, float radius, int[] colors, float[] stops, TileMode tileMode) {
        this.cx = centerX; this.cy = centerY; this.radius = Math.max(0.01f, radius);
        this.colors = colors; this.stops = stops; this.tile = tileMode;
    }

    public RadialGradient(float centerX, float centerY, float radius, int centerColor, int edgeColor, TileMode tileMode) {
        this(centerX, centerY, radius, new int[] { centerColor, edgeColor }, new float[] { 0f, 1f }, tileMode);
    }

    @Override
    public java.awt.Paint toAwtPaint() {
        if (colors == null || colors.length < 2) return null;
        float[] pos = stops;
        if (pos == null || pos.length != colors.length) {
            pos = new float[colors.length];
            for (int i = 0; i < colors.length; i++) pos[i] = i / (float) (colors.length - 1);
        }
        java.awt.Color[] awtColors = new java.awt.Color[colors.length];
        for (int i = 0; i < colors.length; i++) awtColors[i] = Color.toAwt(colors[i]);
        try {
            return new RadialGradientPaint(cx, cy, radius, pos, awtColors, MultipleGradientPaint.CycleMethod.NO_CYCLE);
        } catch (Throwable e) {
            return awtColors[0];
        }
    }
}

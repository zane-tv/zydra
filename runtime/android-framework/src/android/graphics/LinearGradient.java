// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics;

import java.awt.LinearGradientPaint;
import java.awt.MultipleGradientPaint;

public class LinearGradient extends Shader {
    private final float x0, y0, x1, y1;
    private final int[] colors;
    private final float[] positions;
    private final TileMode tile;

    public LinearGradient(float x0, float y0, float x1, float y1, int[] colors, float[] positions, TileMode tile) {
        this.x0 = x0; this.y0 = y0; this.x1 = x1; this.y1 = y1;
        this.colors = colors; this.positions = positions; this.tile = tile;
    }

    public LinearGradient(float x0, float y0, float x1, float y1, int color0, int color1, TileMode tile) {
        this(x0, y0, x1, y1, new int[] { color0, color1 }, new float[] { 0f, 1f }, tile);
    }

    @Override
    public java.awt.Paint toAwtPaint() {
        if (colors == null || colors.length < 2) return null;
        if (x0 == x1 && y0 == y1) return Color.toAwt(colors[0]);
        float[] pos = positions;
        if (pos == null || pos.length != colors.length) {
            pos = new float[colors.length];
            for (int i = 0; i < colors.length; i++) pos[i] = i / (float) (colors.length - 1);
        }
        java.awt.Color[] awtColors = new java.awt.Color[colors.length];
        for (int i = 0; i < colors.length; i++) awtColors[i] = Color.toAwt(colors[i]);
        MultipleGradientPaint.CycleMethod cycle = tile == TileMode.REPEAT ? MultipleGradientPaint.CycleMethod.REPEAT
                : tile == TileMode.MIRROR ? MultipleGradientPaint.CycleMethod.REFLECT
                : MultipleGradientPaint.CycleMethod.NO_CYCLE;
        try {
            return new LinearGradientPaint(x0, y0, x1, y1, pos, awtColors, cycle);
        } catch (Throwable e) {
            return awtColors[0];
        }
    }
}

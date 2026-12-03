// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics.fonts;

import java.util.Objects;

public final class FontStyle {
    public static final int FONT_WEIGHT_MIN = 1;
    public static final int FONT_WEIGHT_THIN = 100;
    public static final int FONT_WEIGHT_EXTRA_LIGHT = 200;
    public static final int FONT_WEIGHT_LIGHT = 300;
    public static final int FONT_WEIGHT_NORMAL = 400;
    public static final int FONT_WEIGHT_MEDIUM = 500;
    public static final int FONT_WEIGHT_SEMI_BOLD = 600;
    public static final int FONT_WEIGHT_BOLD = 700;
    public static final int FONT_WEIGHT_EXTRA_BOLD = 800;
    public static final int FONT_WEIGHT_BLACK = 900;
    public static final int FONT_WEIGHT_MAX = 1000;

    public static final int FONT_SLANT_UPRIGHT = 0;
    public static final int FONT_SLANT_ITALIC = 1;

    private final int weight;
    private final int slant;

    public FontStyle() {
        this(FONT_WEIGHT_NORMAL, FONT_SLANT_UPRIGHT);
    }

    public FontStyle(int weight, int slant) {
        this.weight = Math.max(FONT_WEIGHT_MIN, Math.min(FONT_WEIGHT_MAX, weight));
        this.slant = slant;
    }

    public int getWeight() { return weight; }
    public int getSlant() { return slant; }

    @Override
    public boolean equals(Object o) {
        if (this == o) return true;
        if (!(o instanceof FontStyle other)) return false;
        return weight == other.weight && slant == other.slant;
    }

    @Override
    public int hashCode() { return Objects.hash(weight, slant); }
}

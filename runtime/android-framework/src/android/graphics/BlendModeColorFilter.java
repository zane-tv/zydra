// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics;

public class BlendModeColorFilter extends ColorFilter {
    public final int color;
    public final BlendMode mode;
    public BlendModeColorFilter(int color, BlendMode mode) {
        this.color = color; this.mode = mode;
    }
    public int getColor() { return color; }
    public BlendMode getMode() { return mode; }
}

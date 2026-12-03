// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics;

public class PorterDuffColorFilter extends ColorFilter {
    public final int color;
    public final PorterDuff.Mode mode;
    public PorterDuffColorFilter(int color, PorterDuff.Mode mode) {
        this.color = color; this.mode = mode;
    }
}

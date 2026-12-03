// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view;

import android.graphics.Rect;

public final class WindowMetrics {
    private final Rect bounds;
    private final WindowInsets insets;

    public WindowMetrics(Rect bounds, WindowInsets insets) {
        this.bounds = bounds != null ? new Rect(bounds) : new Rect();
        this.insets = insets != null ? insets : new WindowInsets();
    }

    public Rect getBounds() { return new Rect(bounds); }
    public WindowInsets getWindowInsets() { return insets; }
}

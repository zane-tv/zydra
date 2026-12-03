// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view;

import android.graphics.Insets;
import android.graphics.Rect;
import java.util.*;

public final class DisplayCutout {
    public static final DisplayCutout NO_CUTOUT = new DisplayCutout(Insets.NONE, null, null, null, null);
    private final Insets safeInsets;

    public DisplayCutout(Insets safeInsets, Rect boundLeft, Rect boundTop, Rect boundRight, Rect boundBottom) {
        this.safeInsets = safeInsets != null ? safeInsets : Insets.NONE;
    }

    public DisplayCutout(Rect safeInsets, List<Rect> boundingRects) {
        this.safeInsets = safeInsets != null
                ? Insets.of(safeInsets.left, safeInsets.top, safeInsets.right, safeInsets.bottom)
                : Insets.NONE;
    }

    public int getSafeInsetTop() { return safeInsets.top; }
    public int getSafeInsetBottom() { return safeInsets.bottom; }
    public int getSafeInsetLeft() { return safeInsets.left; }
    public int getSafeInsetRight() { return safeInsets.right; }
    public Insets getWaterfallInsets() { return Insets.NONE; }
    public List<Rect> getBoundingRects() { return Collections.emptyList(); }
    public Rect getBoundingRectLeft() { return new Rect(); }
    public Rect getBoundingRectTop() { return new Rect(); }
    public Rect getBoundingRectRight() { return new Rect(); }
    public Rect getBoundingRectBottom() { return new Rect(); }
}

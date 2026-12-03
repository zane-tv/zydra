// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view;

import android.graphics.Insets;

public final class WindowInsets {
    public static final WindowInsets CONSUMED = new WindowInsets();

    public static final class Type {
        public static int statusBars() { return 1 << 0; }
        public static int navigationBars() { return 1 << 1; }
        public static int captionBar() { return 1 << 2; }
        public static int ime() { return 1 << 3; }
        public static int systemGestures() { return 1 << 4; }
        public static int mandatorySystemGestures() { return 1 << 5; }
        public static int tappableElement() { return 1 << 6; }
        public static int displayCutout() { return 1 << 7; }
        public static int systemBars() { return statusBars() | navigationBars() | captionBar(); }
    }

    public static final class Builder {
        public Builder() {}
        public Builder(WindowInsets insets) {}
        public Builder setInsets(int typeMask, Insets insets) { return this; }
        public Builder setInsetsIgnoringVisibility(int typeMask, Insets insets) { return this; }
        public Builder setVisible(int typeMask, boolean visible) { return this; }
        public Builder setSystemWindowInsets(Insets insets) { return this; }
        public Builder setStableInsets(Insets insets) { return this; }
        public Builder setSystemGestureInsets(Insets insets) { return this; }
        public Builder setMandatorySystemGestureInsets(Insets insets) { return this; }
        public Builder setTappableElementInsets(Insets insets) { return this; }
        public Builder setDisplayCutout(DisplayCutout displayCutout) { return this; }
        public Builder setRoundedCorner(int position, RoundedCorner roundedCorner) { return this; }
        public WindowInsets build() { return new WindowInsets(); }
    }

    public WindowInsets() {}
    public WindowInsets(WindowInsets src) {}

    public Insets getInsets(int typeMask) { return Insets.NONE; }
    public Insets getInsetsIgnoringVisibility(int typeMask) { return Insets.NONE; }
    public boolean isVisible(int typeMask) { return (typeMask & Type.ime()) == 0; }
    public int getSystemWindowInsetLeft() { return 0; }
    public int getSystemWindowInsetTop() { return 0; }
    public int getSystemWindowInsetRight() { return 0; }
    public int getSystemWindowInsetBottom() { return 0; }
    public int getStableInsetLeft() { return 0; }
    public int getStableInsetTop() { return 0; }
    public int getStableInsetRight() { return 0; }
    public int getStableInsetBottom() { return 0; }
    public Insets getSystemGestureInsets() { return Insets.NONE; }
    public Insets getMandatorySystemGestureInsets() { return Insets.NONE; }
    public Insets getTappableElementInsets() { return Insets.NONE; }
    public DisplayCutout getDisplayCutout() { return null; }
    public RoundedCorner getRoundedCorner(int position) { return null; }
    public boolean hasSystemWindowInsets() { return false; }
    public boolean hasStableInsets() { return false; }
    public boolean hasInsets() { return false; }
    public boolean isRound() { return false; }
    public boolean isConsumed() { return false; }
    public WindowInsets consumeSystemWindowInsets() { return CONSUMED; }
    public WindowInsets consumeStableInsets() { return CONSUMED; }
    public WindowInsets consumeDisplayCutout() { return this; }
    public WindowInsets replaceSystemWindowInsets(int left, int top, int right, int bottom) { return this; }
    public WindowInsets replaceSystemWindowInsets(android.graphics.Rect systemWindowInsets) { return this; }
    public WindowInsets inset(int left, int top, int right, int bottom) { return this; }
    public WindowInsets inset(Insets insets) { return this; }

    @Override
    public boolean equals(Object o) {
        return o instanceof WindowInsets;
    }

    @Override
    public int hashCode() {
        return 1;
    }
}

// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view;

public interface WindowInsetsController {
    int APPEARANCE_LIGHT_STATUS_BARS = 1 << 3;
    int APPEARANCE_LIGHT_NAVIGATION_BARS = 1 << 4;
    int BEHAVIOR_DEFAULT = 1;
    int BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE = 2;

    interface OnControllableInsetsChangedListener {
        void onControllableInsetsChanged(WindowInsetsController controller, int typeMask);
    }

    void show(int types);
    void hide(int types);
    void setSystemBarsAppearance(int appearance, int mask);
    int getSystemBarsAppearance();
    void setSystemBarsBehavior(int behavior);
    int getSystemBarsBehavior();
    default void addOnControllableInsetsChangedListener(OnControllableInsetsChangedListener listener) {}
    default void removeOnControllableInsetsChangedListener(OnControllableInsetsChangedListener listener) {}

    static WindowInsetsController createDefault() {
        return new WindowInsetsController() {
            private int appearance = 0;
            private int behavior = BEHAVIOR_DEFAULT;
            @Override public void show(int types) {}
            @Override public void hide(int types) {}
            @Override public void setSystemBarsAppearance(int a, int mask) { appearance = (appearance & ~mask) | (a & mask); }
            @Override public int getSystemBarsAppearance() { return appearance; }
            @Override public void setSystemBarsBehavior(int b) { behavior = b; }
            @Override public int getSystemBarsBehavior() { return behavior; }
        };
    }
}

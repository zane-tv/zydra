// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view;

public interface ViewManager {
    void addView(View view, ViewGroup.LayoutParams params);
    void updateViewLayout(View view, ViewGroup.LayoutParams params);
    void removeView(View view);
}

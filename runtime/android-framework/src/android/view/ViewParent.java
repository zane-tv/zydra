// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view;

import android.graphics.Point;
import android.graphics.Rect;

public interface ViewParent {
    void requestLayout();
    boolean isLayoutRequested();
    void requestTransparentRegion(View child);
    void invalidateChild(View child, Rect r);
    ViewParent invalidateChildInParent(int[] location, Rect r);
    ViewParent getParent();
    void requestChildFocus(View child, View focused);
    void recomputeViewAttributes(View child);
    void clearChildFocus(View child);
    boolean getChildVisibleRect(View child, Rect r, Point offset);
    View focusSearch(View v, int direction);
    void bringChildToFront(View child);
    void focusableViewAvailable(View v);
    void requestDisallowInterceptTouchEvent(boolean disallowIntercept);
    boolean requestChildRectangleOnScreen(View child, Rect rectangle, boolean immediate);
    void childDrawableStateChanged(View child);
    void onDescendantInvalidated(View child, View target);
}

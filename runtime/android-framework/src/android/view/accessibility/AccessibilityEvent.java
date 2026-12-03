// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view.accessibility;

import java.util.*;

public class AccessibilityEvent {
    public static final int TYPE_VIEW_CLICKED = 0x00000001;
    public static final int TYPE_WINDOW_CONTENT_CHANGED = 0x00000800;
    public static final int TYPE_WINDOW_STATE_CHANGED = 0x00000020;

    private int eventType;
    public static AccessibilityEvent obtain() { return new AccessibilityEvent(); }
    public static AccessibilityEvent obtain(int eventType) {
        AccessibilityEvent e = new AccessibilityEvent();
        e.eventType = eventType;
        return e;
    }
    public int getEventType() { return eventType; }
    public void setEventType(int type) { this.eventType = type; }
    public void setPackageName(CharSequence pkg) {}
    public void setClassName(CharSequence cls) {}
    public void setContentChangeTypes(int changeTypes) {}
    public void setSource(android.view.View root, int virtualDescendantId) {}
    public void recycle() {}
}

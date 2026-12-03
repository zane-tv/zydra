// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view.accessibility;

import java.util.*;

public final class AccessibilityManager {
    public interface AccessibilityStateChangeListener {
        void onAccessibilityStateChanged(boolean enabled);
    }
    public interface TouchExplorationStateChangeListener {
        void onTouchExplorationStateChanged(boolean enabled);
    }

    public boolean isEnabled() { return false; }
    public boolean isTouchExplorationEnabled() { return false; }
    public boolean addAccessibilityStateChangeListener(AccessibilityStateChangeListener l) { return true; }
    public boolean removeAccessibilityStateChangeListener(AccessibilityStateChangeListener l) { return true; }
    public boolean addTouchExplorationStateChangeListener(TouchExplorationStateChangeListener l) { return true; }
    public boolean removeTouchExplorationStateChangeListener(TouchExplorationStateChangeListener l) { return true; }
    public List<Object> getEnabledAccessibilityServiceList(int feedbackTypeFlags) { return Collections.emptyList(); }
    public int getRecommendedTimeoutMillis(int originalTimeout, int uiContentFlags) { return originalTimeout; }
    public void sendAccessibilityEvent(AccessibilityEvent event) {}
}

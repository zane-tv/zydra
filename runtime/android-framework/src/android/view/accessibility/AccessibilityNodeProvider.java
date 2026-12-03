// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view.accessibility;

import android.os.Bundle;
import java.util.*;

public class AccessibilityNodeProvider {
    public static final int HOST_VIEW_ID = -1;
    public AccessibilityNodeInfo createAccessibilityNodeInfo(int virtualViewId) { return null; }
    public void addExtraDataToAccessibilityNodeInfo(int virtualViewId, AccessibilityNodeInfo info, String extraDataKey, Bundle arguments) {}
    public boolean performAction(int virtualViewId, int action, Bundle arguments) { return false; }
    public List<AccessibilityNodeInfo> findAccessibilityNodeInfosByText(String text, int virtualViewId) { return Collections.emptyList(); }
    public AccessibilityNodeInfo findFocus(int focus) { return null; }
}

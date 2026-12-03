// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view.accessibility;

import android.os.Bundle;
import java.util.*;

public class AccessibilityNodeInfo {
    public static final int HOST_VIEW_ID = -1;
    public static AccessibilityNodeInfo obtain() { return new AccessibilityNodeInfo(); }
    public static AccessibilityNodeInfo obtain(android.view.View source) { return new AccessibilityNodeInfo(); }
    public void recycle() {}
    public Bundle getExtras() { return new Bundle(); }
}

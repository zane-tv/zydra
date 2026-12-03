// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view.animation;

import android.os.SystemClock;

public class AnimationUtils {
    public static long currentAnimationTimeMillis() {
        return SystemClock.uptimeMillis();
    }
}

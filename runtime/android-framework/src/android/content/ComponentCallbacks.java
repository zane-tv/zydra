// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.content;

import android.content.res.Configuration;

public interface ComponentCallbacks {
    void onConfigurationChanged(Configuration newConfig);
    void onLowMemory();
}

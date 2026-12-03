// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.database;

import android.net.Uri;
import android.os.Handler;

public abstract class ContentObserver {
    private final Handler mHandler;
    public ContentObserver(Handler handler) { this.mHandler = handler; }
    public boolean deliverSelfNotifications() { return false; }
    public void onChange(boolean selfChange) {}
    public void onChange(boolean selfChange, Uri uri) { onChange(selfChange); }
    public void onChange(boolean selfChange, Uri uri, int flags) { onChange(selfChange, uri); }
}

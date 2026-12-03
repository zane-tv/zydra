// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.content;

import android.content.pm.ProviderInfo;
import android.database.Cursor;
import android.net.Uri;

public abstract class ContentProvider implements ComponentCallbacks2 {
    private Context mContext;

    public void attachInfo(Context context, ProviderInfo info) {
        this.mContext = context;
        onCreate();
    }

    public final Context getContext() { return mContext; }
    public final Context requireContext() {
        if (mContext == null) throw new IllegalStateException("Cannot find context from the provider.");
        return mContext;
    }

    public abstract boolean onCreate();
    public abstract Cursor query(Uri uri, String[] projection, String selection, String[] selectionArgs, String sortOrder);
    public abstract String getType(Uri uri);
    public abstract Uri insert(Uri uri, ContentValues values);
    public abstract int delete(Uri uri, String selection, String[] selectionArgs);
    public abstract int update(Uri uri, ContentValues values, String selection, String[] selectionArgs);

    @Override public void onConfigurationChanged(android.content.res.Configuration newConfig) {}
    @Override public void onLowMemory() {}
    @Override public void onTrimMemory(int level) {}
}

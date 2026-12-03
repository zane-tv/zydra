// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.content;

import android.content.pm.*;
import android.content.res.*;
import android.os.*;
import java.io.File;

public class ContextWrapper extends Context {
    Context mBase;

    public ContextWrapper(Context base) {
        this.mBase = base;
    }

    protected void attachBaseContext(Context base) {
        if (mBase != null) throw new IllegalStateException("Base context already set");
        mBase = base;
    }

    public Context getBaseContext() { return mBase; }

    private Context base() {
        if (mBase == null) {
            mBase = com.zydra.runtime.ZydraContextImpl.defaultContext();
        }
        return mBase;
    }

    @Override public AssetManager getAssets() { return base().getAssets(); }
    @Override public Resources getResources() { return base().getResources(); }
    @Override public PackageManager getPackageManager() { return base().getPackageManager(); }
    @Override public ContentResolver getContentResolver() { return base().getContentResolver(); }
    @Override public Looper getMainLooper() { return base().getMainLooper(); }
    @Override public Context getApplicationContext() { return base().getApplicationContext(); }
    @Override public void setTheme(int resid) { base().setTheme(resid); }
    @Override public Resources.Theme getTheme() { return base().getTheme(); }
    @Override public ClassLoader getClassLoader() { return base().getClassLoader(); }
    @Override public String getPackageName() { return base().getPackageName(); }
    @Override public ApplicationInfo getApplicationInfo() { return base().getApplicationInfo(); }
    @Override public SharedPreferences getSharedPreferences(String name, int mode) { return base().getSharedPreferences(name, mode); }
    @Override public File getFilesDir() { return base().getFilesDir(); }
    @Override public File getNoBackupFilesDir() { return base().getNoBackupFilesDir(); }
    @Override public File getExternalFilesDir(String type) { return base().getExternalFilesDir(type); }
    @Override public File getCacheDir() { return base().getCacheDir(); }
    @Override public File getCodeCacheDir() { return base().getCodeCacheDir(); }
    @Override public File getExternalCacheDir() { return base().getExternalCacheDir(); }
    @Override public File getDataDir() { return base().getDataDir(); }
    @Override public File getDir(String name, int mode) { return base().getDir(name, mode); }
    @Override public File getDatabasePath(String name) { return base().getDatabasePath(name); }
    @Override public File getFileStreamPath(String name) { return base().getFileStreamPath(name); }
    @Override public Object getSystemService(String name) { return base().getSystemService(name); }
    @Override public void registerComponentCallbacks(ComponentCallbacks cb) { base().registerComponentCallbacks(cb); }
    @Override public void unregisterComponentCallbacks(ComponentCallbacks cb) { base().unregisterComponentCallbacks(cb); }
}

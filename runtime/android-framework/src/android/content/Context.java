// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.content;

import android.content.pm.*;
import android.content.res.*;
import android.graphics.drawable.Drawable;
import android.os.*;
import android.util.AttributeSet;
import java.io.*;
import java.util.concurrent.Executor;

public abstract class Context {
    public static final int MODE_PRIVATE = 0x0000;
    public static final String WINDOW_SERVICE = "window";
    public static final String LAYOUT_INFLATER_SERVICE = "layout_inflater";
    public static final String ACTIVITY_SERVICE = "activity";
    public static final String POWER_SERVICE = "power";
    public static final String ALARM_SERVICE = "alarm";
    public static final String NOTIFICATION_SERVICE = "notification";
    public static final String KEYGUARD_SERVICE = "keyguard";
    public static final String LOCATION_SERVICE = "location";
    public static final String SEARCH_SERVICE = "search";
    public static final String VIBRATOR_SERVICE = "vibrator";
    public static final String CONNECTIVITY_SERVICE = "connectivity";
    public static final String WIFI_SERVICE = "wifi";
    public static final String AUDIO_SERVICE = "audio";
    public static final String TELEPHONY_SERVICE = "phone";
    public static final String CLIPBOARD_SERVICE = "clipboard";
    public static final String INPUT_METHOD_SERVICE = "input_method";
    public static final String TEXT_SERVICES_MANAGER_SERVICE = "textservices";
    public static final String ACCESSIBILITY_SERVICE = "accessibility";
    public static final String DISPLAY_SERVICE = "display";
    public static final String INPUT_SERVICE = "input";
    public static final String SENSOR_SERVICE = "sensor";
    public static final String UI_MODE_SERVICE = "uimode";
    public static final String DOWNLOAD_SERVICE = "download";
    public static final String STORAGE_SERVICE = "storage";
    public static final String AUTOFILL_MANAGER_SERVICE = "autofill";
    public static final String CONTENT_CAPTURE_MANAGER_SERVICE = "content_capture";
    public static final String TEXT_CLASSIFICATION_SERVICE = "textclassification";
    public static final String LOCALE_SERVICE = "locale";
    public static final String USER_SERVICE = "user";
    public static final String CAMERA_SERVICE = "camera";
    public static final String BATTERY_SERVICE = "batterymanager";
    public static final int RECEIVER_EXPORTED = 0x2;
    public static final int RECEIVER_NOT_EXPORTED = 0x4;

    public abstract AssetManager getAssets();
    public abstract Resources getResources();
    public abstract PackageManager getPackageManager();
    public abstract ContentResolver getContentResolver();
    public abstract Looper getMainLooper();
    public Executor getMainExecutor() {
        Handler h = new Handler(getMainLooper());
        return h::post;
    }
    public abstract Context getApplicationContext();
    public abstract void setTheme(int resid);
    public abstract Resources.Theme getTheme();
    public abstract ClassLoader getClassLoader();
    public abstract String getPackageName();
    public String getOpPackageName() { return getPackageName(); }
    public String getAttributionTag() { return null; }
    public abstract ApplicationInfo getApplicationInfo();
    public abstract SharedPreferences getSharedPreferences(String name, int mode);
    public abstract File getFilesDir();
    public abstract File getNoBackupFilesDir();
    public abstract File getExternalFilesDir(String type);
    public abstract File getCacheDir();
    public abstract File getCodeCacheDir();
    public abstract File getExternalCacheDir();
    public abstract File getDataDir();
    public abstract File getDir(String name, int mode);
    public abstract File getDatabasePath(String name);
    public abstract File getFileStreamPath(String name);
    public FileInputStream openFileInput(String name) throws FileNotFoundException {
        return new FileInputStream(new File(getFilesDir(), name));
    }
    public FileOutputStream openFileOutput(String name, int mode) throws FileNotFoundException {
        return new FileOutputStream(new File(getFilesDir(), name));
    }
    public boolean deleteFile(String name) { return new File(getFilesDir(), name).delete(); }
    public abstract Object getSystemService(String name);
    @SuppressWarnings("unchecked")
    public final <T> T getSystemService(Class<T> serviceClass) {
        if (serviceClass == null) return null;
        String name = getSystemServiceName(serviceClass);
        Object svc = name != null ? getSystemService(name) : null;
        return (svc != null && serviceClass.isInstance(svc)) ? serviceClass.cast(svc) : null;
    }
    public String getSystemServiceName(Class<?> serviceClass) {
        if (serviceClass == null) return null;
        String simple = serviceClass.getSimpleName();
        return switch (simple) {
            case "WindowManager" -> WINDOW_SERVICE;
            case "LayoutInflater" -> LAYOUT_INFLATER_SERVICE;
            case "InputMethodManager" -> INPUT_METHOD_SERVICE;
            case "AccessibilityManager" -> ACCESSIBILITY_SERVICE;
            case "AutofillManager" -> AUTOFILL_MANAGER_SERVICE;
            case "ClipboardManager" -> CLIPBOARD_SERVICE;
            case "DisplayManager" -> DISPLAY_SERVICE;
            case "LocationManager" -> LOCATION_SERVICE;
            case "ConnectivityManager" -> CONNECTIVITY_SERVICE;
            case "PowerManager" -> POWER_SERVICE;
            case "ActivityManager" -> ACTIVITY_SERVICE;
            default -> simple.toLowerCase(java.util.Locale.ROOT);
        };
    }

    public int checkPermission(String permission, int pid, int uid) { return PackageManager.PERMISSION_GRANTED; }
    public int checkSelfPermission(String permission) { return PackageManager.PERMISSION_GRANTED; }
    public int checkCallingOrSelfPermission(String permission) { return PackageManager.PERMISSION_GRANTED; }

    public final String getString(int resId) { return getResources().getString(resId); }
    public final String getString(int resId, Object... formatArgs) { return getResources().getString(resId, formatArgs); }
    public final CharSequence getText(int resId) { return getResources().getText(resId); }
    public final int getColor(int id) { return getResources().getColor(id, getTheme()); }
    public final Drawable getDrawable(int id) { return getResources().getDrawable(id, getTheme()); }
    public final ColorStateList getColorStateList(int id) { return getResources().getColorStateList(id, getTheme()); }

    public final TypedArray obtainStyledAttributes(int[] attrs) { return getTheme().obtainStyledAttributes(attrs); }
    public final TypedArray obtainStyledAttributes(int resid, int[] attrs) { return getTheme().obtainStyledAttributes(resid, attrs); }
    public final TypedArray obtainStyledAttributes(AttributeSet set, int[] attrs) { return getTheme().obtainStyledAttributes(set, attrs, 0, 0); }
    public final TypedArray obtainStyledAttributes(AttributeSet set, int[] attrs, int defStyleAttr, int defStyleRes) {
        return getTheme().obtainStyledAttributes(set, attrs, defStyleAttr, defStyleRes);
    }

    public void registerComponentCallbacks(ComponentCallbacks callback) {}
    public void unregisterComponentCallbacks(ComponentCallbacks callback) {}
    public Intent registerReceiver(BroadcastReceiver receiver, IntentFilter filter) { return null; }
    public Intent registerReceiver(BroadcastReceiver receiver, IntentFilter filter, int flags) { return null; }
    public Intent registerReceiver(BroadcastReceiver receiver, IntentFilter filter, String perm, Handler scheduler) { return null; }
    public Intent registerReceiver(BroadcastReceiver receiver, IntentFilter filter, String perm, Handler scheduler, int flags) { return null; }
    public void unregisterReceiver(BroadcastReceiver receiver) {}
    public void sendBroadcast(Intent intent) {}
    public void startActivity(Intent intent) {}
    public void startActivity(Intent intent, Bundle options) {}
    public ComponentName startService(Intent service) { return null; }
    public ComponentName startForegroundService(Intent service) { return null; }
    public boolean stopService(Intent service) { return true; }
    public Context createConfigurationContext(Configuration overrideConfiguration) { return this; }
    public Context createDeviceProtectedStorageContext() { return this; }
    public boolean isDeviceProtectedStorage() { return false; }
    public boolean isRestricted() { return false; }
    public boolean isUiContext() { return true; }
    public android.view.Display getDisplay() { return android.view.Display.DEFAULT; }
}

// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package com.zydra.runtime;

import android.app.Application;
import android.content.*;
import android.content.pm.*;
import android.content.res.*;
import android.os.*;
import android.util.*;
import android.view.*;
import java.io.*;
import java.util.*;
import java.util.concurrent.ConcurrentHashMap;

/**
 * Concrete {@link Context} backed by Zydra's jailed rootfs, APK {@link AssetManager},
 * parsed {@code resources.arsc}, persistent {@link SharedPreferences}, and Android services.
 */
public final class ZydraContextImpl extends Context {
    private static volatile ZydraContextImpl DEFAULT;

    private final AssetManager assets;
    private final Resources resources;
    private final PackageManager packageManager;
    private final ContentResolver contentResolver;
    private final WindowManager windowManager;
    private final android.view.accessibility.AccessibilityManager accessibilityManager =
            new android.view.accessibility.AccessibilityManager();
    private final android.view.inputmethod.InputMethodManager inputMethodManager =
            new android.view.inputmethod.InputMethodManager();
    private final android.content.ClipboardManager clipboardManager =
            new android.content.ClipboardManager();
    private final android.view.autofill.AutofillManager autofillManager =
            new android.view.autofill.AutofillManager();
    private final android.location.LocationManager locationManager =
            new android.location.LocationManager();
    private final android.net.ConnectivityManager connectivityManager =
            new android.net.ConnectivityManager();
    private final Map<String, SharedPreferences> prefsCache = new ConcurrentHashMap<>();
    private Resources.Theme theme;
    private Application application;
    private ClassLoader classLoader;

    public ZydraContextImpl(ClassLoader classLoader) {
        this.classLoader = classLoader != null ? classLoader : ZydraContextImpl.class.getClassLoader();
        this.assets = new AssetManager();
        this.resources = new Resources(this.assets, new DisplayMetrics(), new Configuration());
        this.theme = this.resources.newTheme();
        this.packageManager = PackageManager.createDefault();
        this.contentResolver = new ContentResolver() {};
        this.windowManager = WindowManager.createDefault();
        DEFAULT = this;
    }

    public static ZydraContextImpl defaultContext() {
        if (DEFAULT == null) new ZydraContextImpl(null);
        return DEFAULT;
    }

    public void setApplication(Application app) { this.application = app; }

    @Override public AssetManager getAssets() { return assets; }
    @Override public Resources getResources() { return resources; }
    @Override public PackageManager getPackageManager() { return packageManager; }
    @Override public ContentResolver getContentResolver() { return contentResolver; }
    @Override public Looper getMainLooper() { return Looper.getMainLooper(); }
    @Override public Context getApplicationContext() { return application != null ? application : this; }
    @Override public void setTheme(int resid) { theme.applyStyle(resid, true); }
    @Override public Resources.Theme getTheme() { return theme; }
    @Override public ClassLoader getClassLoader() { return classLoader; }

    @Override public String getPackageName() {
        ZydraRuntimeBridge b = ZydraRuntimeBridge.get();
        return b != null ? b.packageName : "com.zydra.app";
    }

    @Override public ApplicationInfo getApplicationInfo() {
        try { return packageManager.getApplicationInfo(getPackageName(), 0); }
        catch (Exception e) { return new ApplicationInfo(); }
    }

    @Override public File getDataDir() {
        ZydraRuntimeBridge b = ZydraRuntimeBridge.get();
        File f = b != null ? b.dataDir : new File("/tmp/zydra-data");
        f.mkdirs();
        return f;
    }
    @Override public File getFilesDir() { File f = new File(getDataDir(), "files"); f.mkdirs(); return f; }
    @Override public File getNoBackupFilesDir() { File f = new File(getDataDir(), "no_backup"); f.mkdirs(); return f; }
    @Override public File getExternalFilesDir(String type) {
        File f = new File(getFilesDir(), type != null ? "ext_" + type : "ext");
        f.mkdirs();
        return f;
    }
    @Override public File getCacheDir() { File f = new File(getDataDir(), "cache"); f.mkdirs(); return f; }
    @Override public File getCodeCacheDir() { File f = new File(getDataDir(), "code_cache"); f.mkdirs(); return f; }
    @Override public File getExternalCacheDir() { return getCacheDir(); }
    @Override public File getDir(String name, int mode) { File f = new File(getDataDir(), "app_" + name); f.mkdirs(); return f; }
    @Override public File getDatabasePath(String name) {
        File dir = new File(getDataDir(), "databases");
        dir.mkdirs();
        return new File(dir, name);
    }
    @Override public File getFileStreamPath(String name) { return new File(getFilesDir(), name); }

    @Override
    public SharedPreferences getSharedPreferences(String name, int mode) {
        String key = (name == null || name.isEmpty()) ? "default" : name;
        return prefsCache.computeIfAbsent(key, k -> new FileSharedPreferences(new File(new File(getDataDir(), "shared_prefs"), k + ".properties")));
    }

    @Override
    public Object getSystemService(String name) {
        if (name == null) return null;
        return switch (name) {
            case WINDOW_SERVICE -> windowManager;
            case LAYOUT_INFLATER_SERVICE -> LayoutInflater.from(this);
            case ACCESSIBILITY_SERVICE -> accessibilityManager;
            case AUTOFILL_MANAGER_SERVICE -> autofillManager;
            case INPUT_METHOD_SERVICE -> inputMethodManager;
            case CLIPBOARD_SERVICE -> clipboardManager;
            case LOCATION_SERVICE -> locationManager;
            case CONNECTIVITY_SERVICE -> connectivityManager;
            default -> null;
        };
    }

    private static final class FileSharedPreferences implements SharedPreferences {
        private final File file;
        private final Map<String, Object> data = new ConcurrentHashMap<>();
        private final List<OnSharedPreferenceChangeListener> listeners = new ArrayList<>();

        FileSharedPreferences(File file) {
            this.file = file;
            load();
        }

        private void load() {
            if (!file.isFile()) return;
            Properties p = new Properties();
            try (FileInputStream in = new FileInputStream(file)) {
                p.load(in);
                for (String k : p.stringPropertyNames()) data.put(k, p.getProperty(k));
            } catch (IOException ignored) {}
        }

        private void save() {
            file.getParentFile().mkdirs();
            Properties p = new Properties();
            for (var e : data.entrySet()) {
                if (e.getValue() != null) p.setProperty(e.getKey(), String.valueOf(e.getValue()));
            }
            try (FileOutputStream out = new FileOutputStream(file)) {
                p.store(out, "Zydra SharedPreferences");
            } catch (IOException ignored) {}
        }

        @Override public Map<String, ?> getAll() { return new HashMap<>(data); }
        @Override public String getString(String key, String def) {
            Object o = data.get(key); return o != null ? String.valueOf(o) : def;
        }
        @Override @SuppressWarnings("unchecked")
        public Set<String> getStringSet(String key, Set<String> def) {
            Object o = data.get(key); return (o instanceof Set<?> s) ? (Set<String>) s : def;
        }
        @Override public int getInt(String key, int def) {
            Object o = data.get(key);
            if (o instanceof Number n) return n.intValue();
            if (o instanceof String s) try { return Integer.parseInt(s); } catch (Exception ignored) {}
            return def;
        }
        @Override public long getLong(String key, long def) {
            Object o = data.get(key);
            if (o instanceof Number n) return n.longValue();
            if (o instanceof String s) try { return Long.parseLong(s); } catch (Exception ignored) {}
            return def;
        }
        @Override public float getFloat(String key, float def) {
            Object o = data.get(key);
            if (o instanceof Number n) return n.floatValue();
            if (o instanceof String s) try { return Float.parseFloat(s); } catch (Exception ignored) {}
            return def;
        }
        @Override public boolean getBoolean(String key, boolean def) {
            Object o = data.get(key);
            if (o instanceof Boolean b) return b;
            if (o instanceof String s) return Boolean.parseBoolean(s);
            return def;
        }
        @Override public boolean contains(String key) { return data.containsKey(key); }
        @Override public void registerOnSharedPreferenceChangeListener(OnSharedPreferenceChangeListener l) { if (l != null) listeners.add(l); }
        @Override public void unregisterOnSharedPreferenceChangeListener(OnSharedPreferenceChangeListener l) { listeners.remove(l); }

        @Override
        public Editor edit() {
            return new Editor() {
                private final Map<String, Object> staged = new LinkedHashMap<>();
                private boolean clear = false;
                @Override public Editor putString(String k, String v) { staged.put(k, v); return this; }
                @Override public Editor putStringSet(String k, Set<String> v) { staged.put(k, v); return this; }
                @Override public Editor putInt(String k, int v) { staged.put(k, v); return this; }
                @Override public Editor putLong(String k, long v) { staged.put(k, v); return this; }
                @Override public Editor putFloat(String k, float v) { staged.put(k, v); return this; }
                @Override public Editor putBoolean(String k, boolean v) { staged.put(k, v); return this; }
                @Override public Editor remove(String k) { staged.put(k, null); return this; }
                @Override public Editor clear() { clear = true; return this; }
                @Override public boolean commit() {
                    if (clear) data.clear();
                    for (var e : staged.entrySet()) {
                        if (e.getValue() == null) data.remove(e.getKey());
                        else data.put(e.getKey(), e.getValue());
                    }
                    save();
                    for (String k : staged.keySet()) {
                        for (OnSharedPreferenceChangeListener l : new ArrayList<>(listeners)) {
                            l.onSharedPreferenceChanged(FileSharedPreferences.this, k);
                        }
                    }
                    return true;
                }
                @Override public void apply() { commit(); }
            };
        }
    }
}

// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.app;

import android.content.*;
import android.content.res.Configuration;
import android.os.Bundle;
import java.util.*;

public class Application extends ContextWrapper implements ComponentCallbacks2 {
    public interface ActivityLifecycleCallbacks {
        default void onActivityPreCreated(Activity activity, Bundle savedInstanceState) {}
        void onActivityCreated(Activity activity, Bundle savedInstanceState);
        default void onActivityPostCreated(Activity activity, Bundle savedInstanceState) {}
        default void onActivityPreStarted(Activity activity) {}
        void onActivityStarted(Activity activity);
        default void onActivityPostStarted(Activity activity) {}
        default void onActivityPreResumed(Activity activity) {}
        void onActivityResumed(Activity activity);
        default void onActivityPostResumed(Activity activity) {}
        default void onActivityPrePaused(Activity activity) {}
        void onActivityPaused(Activity activity);
        default void onActivityPostPaused(Activity activity) {}
        default void onActivityPreStopped(Activity activity) {}
        void onActivityStopped(Activity activity);
        default void onActivityPostStopped(Activity activity) {}
        default void onActivityPreSaveInstanceState(Activity activity, Bundle outState) {}
        void onActivitySaveInstanceState(Activity activity, Bundle outState);
        default void onActivityPostSaveInstanceState(Activity activity, Bundle outState) {}
        default void onActivityPreDestroyed(Activity activity) {}
        void onActivityDestroyed(Activity activity);
        default void onActivityPostDestroyed(Activity activity) {}
    }

    private final List<ActivityLifecycleCallbacks> lifecycleCallbacks = new ArrayList<>();
    private final List<ComponentCallbacks> componentCallbacks = new ArrayList<>();

    public Application() {
        super(null);
    }

    public void zydraAttach(Context base) {
        if (getBaseContext() == null) {
            attachBaseContext(base);
        }
    }

    public void onCreate() {}
    public void onTerminate() {}

    @Override
    public void onConfigurationChanged(Configuration newConfig) {
        for (ComponentCallbacks cb : new ArrayList<>(componentCallbacks)) cb.onConfigurationChanged(newConfig);
    }

    @Override
    public void onLowMemory() {
        for (ComponentCallbacks cb : new ArrayList<>(componentCallbacks)) cb.onLowMemory();
    }

    @Override
    public void onTrimMemory(int level) {
        for (ComponentCallbacks cb : new ArrayList<>(componentCallbacks)) {
            if (cb instanceof ComponentCallbacks2 cb2) cb2.onTrimMemory(level);
        }
    }

    @Override
    public void registerComponentCallbacks(ComponentCallbacks callback) {
        if (callback != null) componentCallbacks.add(callback);
    }

    @Override
    public void unregisterComponentCallbacks(ComponentCallbacks callback) {
        componentCallbacks.remove(callback);
    }

    public void registerActivityLifecycleCallbacks(ActivityLifecycleCallbacks callback) {
        if (callback != null) lifecycleCallbacks.add(callback);
    }

    public void unregisterActivityLifecycleCallbacks(ActivityLifecycleCallbacks callback) {
        lifecycleCallbacks.remove(callback);
    }

    public void dispatchActivityCreated(Activity a, Bundle saved) {
        for (ActivityLifecycleCallbacks cb : new ArrayList<>(lifecycleCallbacks)) cb.onActivityCreated(a, saved);
    }
    public void dispatchActivityStarted(Activity a) {
        for (ActivityLifecycleCallbacks cb : new ArrayList<>(lifecycleCallbacks)) cb.onActivityStarted(a);
    }
    public void dispatchActivityResumed(Activity a) {
        for (ActivityLifecycleCallbacks cb : new ArrayList<>(lifecycleCallbacks)) cb.onActivityResumed(a);
    }
    public void dispatchActivityPaused(Activity a) {
        for (ActivityLifecycleCallbacks cb : new ArrayList<>(lifecycleCallbacks)) cb.onActivityPaused(a);
    }
    public void dispatchActivityStopped(Activity a) {
        for (ActivityLifecycleCallbacks cb : new ArrayList<>(lifecycleCallbacks)) cb.onActivityStopped(a);
    }
    public void dispatchActivityDestroyed(Activity a) {
        for (ActivityLifecycleCallbacks cb : new ArrayList<>(lifecycleCallbacks)) cb.onActivityDestroyed(a);
    }

    @Override
    public Context getApplicationContext() { return this; }

    public static String getProcessName() {
        com.zydra.runtime.ZydraRuntimeBridge b = com.zydra.runtime.ZydraRuntimeBridge.get();
        return b != null ? b.packageName : "com.zydra.app";
    }
}

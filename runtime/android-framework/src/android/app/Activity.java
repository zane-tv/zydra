// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.app;

import android.content.*;
import android.content.res.Configuration;
import android.os.*;
import android.view.*;

public class Activity extends ContextThemeWrapper
        implements LayoutInflater.Factory2, Window.Callback, KeyEvent.Callback,
                   View.OnCreateContextMenuListener, ComponentCallbacks2 {
    public static final int RESULT_CANCELED = 0;
    public static final int RESULT_OK = -1;

    private Application mApplication;
    private Window mWindow;
    private WindowManager mWindowManager;
    private Intent mIntent = new Intent(Intent.ACTION_MAIN);
    private ComponentName mComponent;
    private CharSequence mTitle = "";
    private boolean mFinished = false;
    private boolean mDestroyed = false;
    private Object mLastNonConfigurationInstance;
    private FragmentManager mFragmentManager;
    private final java.util.List<Application.ActivityLifecycleCallbacks> mActivityLifecycleCallbacks =
            new java.util.ArrayList<>();
    private final android.window.OnBackInvokedDispatcher mBackDispatcher =
            new android.window.OnBackInvokedDispatcher() {
                @Override public void registerOnBackInvokedCallback(int priority, android.window.OnBackInvokedCallback callback) {}
                @Override public void unregisterOnBackInvokedCallback(android.window.OnBackInvokedCallback callback) {}
            };

    public Activity() {
        super();
    }

    public final void zydraAttach(Context base, Application app, ComponentName component, Intent intent) {
        if (getBaseContext() == null) attachBaseContext(base);
        this.mApplication = app != null ? app : new Application();
        this.mComponent = component;
        if (intent != null) this.mIntent = intent;
        this.mWindow = new Window(this);
        this.mWindow.setCallback(this);
        this.mWindowManager = WindowManager.createDefault();
    }

    private Window ensureWindow() {
        if (mWindow == null) {
            mWindow = new Window(this);
            mWindow.setCallback(this);
        }
        return mWindow;
    }

    public final Application getApplication() { return mApplication; }
    public Window getWindow() { return ensureWindow(); }
    public WindowManager getWindowManager() {
        if (mWindowManager == null) mWindowManager = WindowManager.createDefault();
        return mWindowManager;
    }
    public Intent getIntent() { return mIntent; }
    public void setIntent(Intent newIntent) { mIntent = newIntent; }
    public ComponentName getComponentName() {
        if (mComponent == null) mComponent = new ComponentName(getPackageName(), getClass().getName());
        return mComponent;
    }
    public LayoutInflater getLayoutInflater() { return ensureWindow().getLayoutInflater(); }
    public FragmentManager getFragmentManager() {
        if (mFragmentManager == null) mFragmentManager = new FragmentManager(this);
        return mFragmentManager;
    }
    public android.window.OnBackInvokedDispatcher getOnBackInvokedDispatcher() { return mBackDispatcher; }

    public void setContentView(int layoutResID) {
        View v = getLayoutInflater().inflate(layoutResID, null, false);
        ensureWindow().setContentView(v);
    }
    public void setContentView(View view) { ensureWindow().setContentView(view); }
    public void setContentView(View view, ViewGroup.LayoutParams params) { ensureWindow().setContentView(view, params); }
    public void addContentView(View view, ViewGroup.LayoutParams params) { ensureWindow().addContentView(view, params); }
    public <T extends View> T findViewById(int id) { return ensureWindow().findViewById(id); }

    public final void runOnUiThread(Runnable action) {
        if (action == null) return;
        if (Looper.getMainLooper().isCurrentThread()) {
            action.run();
        } else {
            new Handler(Looper.getMainLooper()).post(action);
        }
    }

    public SharedPreferences getPreferences(int mode) {
        return getSharedPreferences(getClass().getSimpleName(), mode);
    }

    public void setTitle(CharSequence title) { mTitle = title != null ? title : ""; }
    public void setTitle(int titleId) { setTitle(getText(titleId)); }
    public CharSequence getTitle() { return mTitle; }
    public boolean isFinishing() { return mFinished; }
    public boolean isDestroyed() { return mDestroyed; }
    public boolean isChangingConfigurations() { return false; }
    public boolean isInMultiWindowMode() { return false; }
    public boolean isInPictureInPictureMode() { return false; }
    public boolean isTaskRoot() { return true; }
    public Activity getParent() { return null; }
    public void finish() { mFinished = true; }
    public void finishAffinity() { mFinished = true; }
    public void reportFullyDrawn() {}
    public void invalidateOptionsMenu() {}
    public void recreate() {}
    public void setRequestedOrientation(int requestedOrientation) {}
    public int getRequestedOrientation() { return 1; }
    public void overridePendingTransition(int enterAnim, int exitAnim) {}
    public void requestPermissions(String[] permissions, int requestCode) {
        int[] results = new int[permissions != null ? permissions.length : 0];
        onRequestPermissionsResult(requestCode, permissions != null ? permissions : new String[0], results);
    }
    public boolean shouldShowRequestPermissionRationale(String permission) { return false; }
    public void startActivityForResult(Intent intent, int requestCode) {}
    public void startActivityForResult(Intent intent, int requestCode, Bundle options) {}
    public Object onRetainNonConfigurationInstance() { return null; }
    public Object getLastNonConfigurationInstance() { return mLastNonConfigurationInstance; }

    public void registerActivityLifecycleCallbacks(Application.ActivityLifecycleCallbacks callback) {
        if (callback != null) mActivityLifecycleCallbacks.add(callback);
    }
    public void unregisterActivityLifecycleCallbacks(Application.ActivityLifecycleCallbacks callback) {
        mActivityLifecycleCallbacks.remove(callback);
    }

    public void performCreate(Bundle savedInstanceState) {
        onCreate(savedInstanceState);
        for (Application.ActivityLifecycleCallbacks cb : new java.util.ArrayList<>(mActivityLifecycleCallbacks)) {
            cb.onActivityPostCreated(this, savedInstanceState);
        }
        if (mApplication != null) mApplication.dispatchActivityCreated(this, savedInstanceState);
        onPostCreate(savedInstanceState);
    }
    public void performStart() {
        onStart();
        for (Application.ActivityLifecycleCallbacks cb : new java.util.ArrayList<>(mActivityLifecycleCallbacks)) {
            cb.onActivityPostStarted(this);
        }
        if (mApplication != null) mApplication.dispatchActivityStarted(this);
    }
    public void performResume() {
        onResume();
        for (Application.ActivityLifecycleCallbacks cb : new java.util.ArrayList<>(mActivityLifecycleCallbacks)) {
            cb.onActivityPostResumed(this);
        }
        if (mApplication != null) mApplication.dispatchActivityResumed(this);
        onPostResume();
    }
    public void performDestroy() {
        mDestroyed = true;
        onDestroy();
        for (Application.ActivityLifecycleCallbacks cb : new java.util.ArrayList<>(mActivityLifecycleCallbacks)) {
            cb.onActivityPreDestroyed(this);
        }
        if (mApplication != null) mApplication.dispatchActivityDestroyed(this);
    }

    protected void onCreate(Bundle savedInstanceState) {}
    protected void onPostCreate(Bundle savedInstanceState) {}
    protected void onStart() {}
    protected void onRestart() {}
    protected void onResume() {}
    protected void onPostResume() {}
    protected void onPause() {}
    protected void onStop() {}
    protected void onDestroy() {}
    protected void onSaveInstanceState(Bundle outState) {}
    protected void onRestoreInstanceState(Bundle savedInstanceState) {}
    protected void onNewIntent(Intent intent) {}
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {}
    public void onRequestPermissionsResult(int requestCode, String[] permissions, int[] grantResults) {}
    public void onBackPressed() { finish(); }
    public void onUserLeaveHint() {}
    public void onMultiWindowModeChanged(boolean isInMultiWindowMode, Configuration newConfig) {}
    public void onPictureInPictureModeChanged(boolean isInPictureInPictureMode, Configuration newConfig) {}

    @Override public void onConfigurationChanged(Configuration newConfig) {}
    @Override public void onLowMemory() {}
    @Override public void onTrimMemory(int level) {}
    @Override public void onContentChanged() {}
    @Override public void onWindowFocusChanged(boolean hasFocus) {}
    @Override public boolean dispatchTouchEvent(MotionEvent ev) { return ensureWindow().getDecorView().dispatchTouchEvent(ev); }
    @Override public boolean dispatchKeyEvent(KeyEvent event) { return ensureWindow().getDecorView().dispatchKeyEvent(event); }
    @Override public boolean onKeyDown(int keyCode, KeyEvent event) {
        if (keyCode == KeyEvent.KEYCODE_BACK) { onBackPressed(); return true; }
        return false;
    }
    @Override public boolean onKeyLongPress(int keyCode, KeyEvent event) { return false; }
    @Override public boolean onKeyUp(int keyCode, KeyEvent event) { return false; }
    @Override public boolean onKeyMultiple(int keyCode, int count, KeyEvent event) { return false; }
    @Override public View onCreateView(String name, Context context, android.util.AttributeSet attrs) { return null; }
    @Override public View onCreateView(View parent, String name, Context context, android.util.AttributeSet attrs) { return null; }
    @Override public void onCreateContextMenu(Object menu, View v, Object menuInfo) {}
}

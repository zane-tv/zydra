// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view;

import android.content.Context;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.Drawable;
import android.widget.FrameLayout;

public class Window {
    public static final int ID_ANDROID_CONTENT = android.R.id.content;
    public static final int FEATURE_NO_TITLE = 1;
    public static final int FEATURE_ACTION_BAR = 8;

    public interface Callback {
        boolean dispatchKeyEvent(KeyEvent event);
        boolean dispatchTouchEvent(MotionEvent event);
        void onContentChanged();
        void onWindowFocusChanged(boolean hasFocus);
    }

    private final Context mContext;
    private final FrameLayout mDecor;
    private final FrameLayout mContentParent;
    private final WindowManager.LayoutParams mAttributes = new WindowManager.LayoutParams();
    private Callback mCallback;
    private int mStatusBarColor = 0xFF000000;
    private int mNavigationBarColor = 0xFF000000;
    private boolean mDecorFitsSystemWindows = true;
    private WindowInsetsController mInsetsController = WindowInsetsController.createDefault();

    public Window(Context context) {
        this.mContext = context;
        this.mDecor = new FrameLayout(context);
        this.mDecor.setBackgroundColor(0xFFFFFFFF);
        this.mContentParent = new FrameLayout(context);
        this.mContentParent.setId(ID_ANDROID_CONTENT);
        this.mDecor.addView(this.mContentParent, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
    }

    public Context getContext() { return mContext; }
    public View getDecorView() { return mDecor; }
    public View peekDecorView() { return mDecor; }
    public FrameLayout getContentParent() { return mContentParent; }
    public void setCallback(Callback cb) { mCallback = cb; }
    public Callback getCallback() { return mCallback; }
    public WindowManager.LayoutParams getAttributes() { return mAttributes; }
    public void setAttributes(WindowManager.LayoutParams a) { if (a != null) mAttributes.flags = a.flags; }
    public void addFlags(int flags) { mAttributes.flags |= flags; }
    public void clearFlags(int flags) { mAttributes.flags &= ~flags; }
    public void setFlags(int flags, int mask) { mAttributes.flags = (mAttributes.flags & ~mask) | (flags & mask); }
    public void setSoftInputMode(int mode) { mAttributes.softInputMode = mode; }
    public void setStatusBarColor(int color) { mStatusBarColor = color; }
    public int getStatusBarColor() { return mStatusBarColor; }
    public void setNavigationBarColor(int color) { mNavigationBarColor = color; }
    public int getNavigationBarColor() { return mNavigationBarColor; }
    public void setStatusBarContrastEnforced(boolean ensureContrast) {}
    public void setNavigationBarContrastEnforced(boolean ensureContrast) {}
    public void setDecorFitsSystemWindows(boolean decorFitsSystemWindows) { mDecorFitsSystemWindows = decorFitsSystemWindows; }
    public WindowInsetsController getInsetsController() { return mInsetsController; }
    public void setBackgroundDrawable(Drawable drawable) { mDecor.setBackground(drawable); }
    public void setBackgroundDrawableResource(int resId) { mDecor.setBackgroundResource(resId); }
    public boolean requestFeature(int featureId) { return true; }
    public void setTitle(CharSequence title) {}
    public void setLayout(int width, int height) {}

    public void setContentView(View view) {
        setContentView(view, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
    }

    public void setContentView(View view, ViewGroup.LayoutParams params) {
        mContentParent.removeAllViews();
        if (view != null) {
            mContentParent.addView(view, params != null ? params : new ViewGroup.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        }
        if (mCallback != null) mCallback.onContentChanged();
    }

    public void addContentView(View view, ViewGroup.LayoutParams params) {
        if (view != null) mContentParent.addView(view, params);
        if (mCallback != null) mCallback.onContentChanged();
    }

    public <T extends View> T findViewById(int id) {
        return mDecor.findViewById(id);
    }

    public LayoutInflater getLayoutInflater() {
        return LayoutInflater.from(mContext);
    }
}

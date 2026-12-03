// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view;

import android.content.*;
import android.content.res.*;

public class ContextThemeWrapper extends ContextWrapper {
    private int mThemeResource;
    private Resources.Theme mTheme;
    private LayoutInflater mInflater;

    public ContextThemeWrapper() { super(null); }
    public ContextThemeWrapper(Context base, int themeResId) {
        super(base);
        this.mThemeResource = themeResId;
    }
    public ContextThemeWrapper(Context base, Resources.Theme theme) {
        super(base);
        this.mTheme = theme;
    }

    @Override
    public void setTheme(int resid) {
        this.mThemeResource = resid;
        if (mTheme == null && getResources() != null) mTheme = getResources().newTheme();
        if (mTheme != null) mTheme.applyStyle(resid, true);
    }

    @Override
    public Resources.Theme getTheme() {
        if (mTheme == null) mTheme = getResources().newTheme();
        return mTheme;
    }

    @Override
    public Object getSystemService(String name) {
        if (LAYOUT_INFLATER_SERVICE.equals(name)) {
            if (mInflater == null) mInflater = LayoutInflater.from(getBaseContext()).cloneInContext(this);
            return mInflater;
        }
        return super.getSystemService(name);
    }

    public void applyOverrideConfiguration(Configuration overrideConfiguration) {}
}

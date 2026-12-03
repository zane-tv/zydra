// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view;

import android.content.Context;
import android.widget.FrameLayout;

public class LayoutInflater {
    public interface Factory {
        View onCreateView(String name, Context context, android.util.AttributeSet attrs);
    }
    public interface Factory2 extends Factory {
        View onCreateView(View parent, String name, Context context, android.util.AttributeSet attrs);
    }

    private final Context mContext;
    private Factory mFactory;
    private Factory2 mFactory2;

    protected LayoutInflater(Context context) { this.mContext = context; }

    public static LayoutInflater from(Context context) {
        return new LayoutInflater(context);
    }

    public LayoutInflater cloneInContext(Context newContext) {
        return new LayoutInflater(newContext);
    }

    public Context getContext() { return mContext; }
    public Factory getFactory() { return mFactory; }
    public Factory2 getFactory2() { return mFactory2; }
    public void setFactory(Factory factory) { mFactory = factory; }
    public void setFactory2(Factory2 factory) { mFactory2 = factory; mFactory = factory; }

    public View inflate(int resource, ViewGroup root) {
        return inflate(resource, root, root != null);
    }

    public View inflate(int resource, ViewGroup root, boolean attachToRoot) {
        FrameLayout container = new FrameLayout(mContext);
        if (root != null && attachToRoot) {
            root.addView(container);
            return root;
        }
        return container;
    }
}

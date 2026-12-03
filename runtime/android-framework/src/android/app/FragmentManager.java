// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.app;

import java.util.*;

@Deprecated
public class FragmentManager {
    private final Activity mActivity;
    private final Map<String, Fragment> mByTag = new LinkedHashMap<>();
    private final List<Runnable> mPending = new ArrayList<>();

    public FragmentManager(Activity activity) { this.mActivity = activity; }

    public Fragment findFragmentByTag(String tag) { return mByTag.get(tag); }
    public Fragment findFragmentById(int id) { return null; }

    public FragmentTransaction beginTransaction() {
        return new FragmentTransaction() {
            private final List<Runnable> ops = new ArrayList<>();
            @Override public FragmentTransaction add(Fragment fragment, String tag) {
                ops.add(() -> {
                    if (fragment != null) {
                        fragment.mActivity = mActivity;
                        fragment.mTag = tag;
                        if (tag != null) mByTag.put(tag, fragment);
                        fragment.onAttach(mActivity);
                        fragment.onCreate(null);
                        fragment.onActivityCreated(null);
                    }
                });
                return this;
            }
            @Override public FragmentTransaction add(int containerViewId, Fragment fragment, String tag) {
                return add(fragment, tag);
            }
            @Override public FragmentTransaction remove(Fragment fragment) {
                ops.add(() -> { if (fragment != null && fragment.mTag != null) mByTag.remove(fragment.mTag); });
                return this;
            }
            @Override public int commit() { mPending.addAll(ops); return 0; }
            @Override public int commitAllowingStateLoss() { return commit(); }
            @Override public void commitNow() { for (Runnable r : ops) r.run(); }
            @Override public void commitNowAllowingStateLoss() { commitNow(); }
        };
    }

    public boolean executePendingTransactions() {
        if (mPending.isEmpty()) return false;
        List<Runnable> copy = new ArrayList<>(mPending);
        mPending.clear();
        for (Runnable r : copy) r.run();
        return true;
    }
}

// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.app;

import java.util.*;

@Deprecated
public abstract class FragmentTransaction {
    public abstract FragmentTransaction add(Fragment fragment, String tag);
    public abstract FragmentTransaction add(int containerViewId, Fragment fragment, String tag);
    public abstract FragmentTransaction remove(Fragment fragment);
    public abstract int commit();
    public abstract int commitAllowingStateLoss();
    public abstract void commitNow();
    public abstract void commitNowAllowingStateLoss();
}

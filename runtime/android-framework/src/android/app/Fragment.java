// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.app;

import android.content.Context;
import android.os.Bundle;
import android.view.*;

@Deprecated
public class Fragment {
    Activity mActivity;
    String mTag;

    public Activity getActivity() { return mActivity; }
    public Context getContext() { return mActivity; }
    public void onAttach(Activity activity) { mActivity = activity; }
    public void onAttach(Context context) { if (context instanceof Activity a) mActivity = a; }
    public void onCreate(Bundle savedInstanceState) {}
    public void onActivityCreated(Bundle savedInstanceState) {}
    public void onStart() {}
    public void onResume() {}
    public void onPause() {}
    public void onStop() {}
    public void onDestroy() {}
}

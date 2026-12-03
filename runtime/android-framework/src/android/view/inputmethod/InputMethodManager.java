// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view.inputmethod;

import android.os.IBinder;
import android.os.ResultReceiver;
import android.view.View;

public final class InputMethodManager {
    private static volatile View sActiveView;
    private static volatile Object sActiveConnection;

    public static View zydraActiveView() { return sActiveView; }
    public static Object zydraActiveConnection() { return sActiveConnection; }

    private static void refreshConnection(View view) {
        if (view == null) return;
        sActiveView = view;
        try {
            java.lang.reflect.Method m = view.getClass().getMethod("onCreateInputConnection", EditorInfo.class);
            sActiveConnection = m.invoke(view, new EditorInfo());
        } catch (Throwable ignored) {}
    }

    public boolean showSoftInput(View view, int flags) {
        refreshConnection(view);
        return sActiveConnection != null;
    }
    public boolean showSoftInput(View view, int flags, ResultReceiver resultReceiver) {
        return showSoftInput(view, flags);
    }
    public boolean hideSoftInputFromWindow(IBinder windowToken, int flags) {
        sActiveConnection = null;
        return true;
    }
    public boolean hideSoftInputFromWindow(IBinder windowToken, int flags, ResultReceiver resultReceiver) {
        return hideSoftInputFromWindow(windowToken, flags);
    }
    public void restartInput(View view) {
        refreshConnection(view);
    }
    public void updateSelection(View view, int selStart, int selEnd, int candidatesStart, int candidatesEnd) {}
    public void updateExtractedText(View view, int token, ExtractedText text) {}
    public void updateCursorAnchorInfo(View view, CursorAnchorInfo cursorAnchorInfo) {}
    public boolean isActive() { return sActiveView != null; }
    public boolean isActive(View view) { return view != null && view == sActiveView; }
}

// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view.autofill;

import android.graphics.Rect;
import android.view.View;

public final class AutofillManager {
    public abstract static class AutofillCallback {
        public void onAutofillEvent(View view, int event) {}
        public void onAutofillEvent(View view, int virtualId, int event) {}
    }

    public boolean isEnabled() { return false; }
    public boolean isAutofillSupported() { return false; }
    public void registerCallback(AutofillCallback callback) {}
    public void unregisterCallback(AutofillCallback callback) {}
    public void notifyViewEntered(View view) {}
    public void notifyViewEntered(View view, int virtualId, Rect absBounds) {}
    public void notifyViewExited(View view) {}
    public void notifyViewExited(View view, int virtualId) {}
    public void notifyValueChanged(View view) {}
    public void notifyValueChanged(View view, int virtualId, AutofillValue value) {}
    public void notifyViewVisibilityChanged(View view, int virtualId, boolean isVisible) {}
    public void requestAutofill(View view, int virtualId, Rect absBounds) {}
    public void commit() {}
    public void cancel() {}
}

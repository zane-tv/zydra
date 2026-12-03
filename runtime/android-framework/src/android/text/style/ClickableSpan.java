// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.text.style;

import android.text.TextPaint;
import android.view.View;

public abstract class ClickableSpan extends CharacterStyle implements UpdateAppearance {
    public abstract void onClick(View widget);
    @Override public void updateDrawState(TextPaint ds) {
        if (ds != null) {
            ds.setColor(ds.linkColor);
            ds.setUnderlineText(true);
        }
    }
}

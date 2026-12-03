// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.text.style;

import android.text.TextPaint;

public class UnderlineSpan extends CharacterStyle implements UpdateAppearance {
    @Override public void updateDrawState(TextPaint ds) { if (ds != null) ds.setUnderlineText(true); }
}

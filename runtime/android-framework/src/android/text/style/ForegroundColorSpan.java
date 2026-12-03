// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.text.style;

import android.text.TextPaint;

public class ForegroundColorSpan extends CharacterStyle implements UpdateAppearance {
    private final int color;
    public ForegroundColorSpan(int color) { this.color = color; }
    public int getForegroundColor() { return color; }
    @Override public void updateDrawState(TextPaint tp) { if (tp != null) tp.setColor(color); }
}

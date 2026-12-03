// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.text.style;

import android.text.TextPaint;

public class BackgroundColorSpan extends CharacterStyle implements UpdateAppearance {
    private final int color;
    public BackgroundColorSpan(int color) { this.color = color; }
    public int getBackgroundColor() { return color; }
    @Override public void updateDrawState(TextPaint tp) { if (tp != null) tp.bgColor = color; }
}

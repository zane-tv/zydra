// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.text;

public final class SpannedString extends SpannableString {
    public SpannedString(CharSequence source) {
        super(source);
    }

    public static SpannedString valueOf(CharSequence source) {
        if (source instanceof SpannedString s) return s;
        return new SpannedString(source);
    }
}

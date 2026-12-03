// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view.autofill;

public final class AutofillValue {
    private final CharSequence text;
    private AutofillValue(CharSequence text) { this.text = text; }
    public static AutofillValue forText(CharSequence value) { return new AutofillValue(value); }
    public boolean isText() { return text != null; }
    public CharSequence getTextValue() { return text; }
}

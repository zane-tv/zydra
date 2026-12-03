// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.text;

public interface Spannable extends Spanned {
    void setSpan(Object what, int start, int end, int flags);
    void removeSpan(Object what);

    class Factory {
        private static final Factory sInstance = new Factory();
        public static Factory getInstance() { return sInstance; }
        public Spannable newSpannable(CharSequence source) {
            return new SpannableString(source);
        }
    }
}

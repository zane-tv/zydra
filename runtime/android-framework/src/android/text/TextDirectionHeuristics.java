// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.text;

public class TextDirectionHeuristics {
    private static final TextDirectionHeuristic LTR_IMPL = new TextDirectionHeuristic() {
        @Override public boolean isRtl(char[] array, int start, int count) { return false; }
        @Override public boolean isRtl(CharSequence cs, int start, int count) { return false; }
    };
    private static final TextDirectionHeuristic RTL_IMPL = new TextDirectionHeuristic() {
        @Override public boolean isRtl(char[] array, int start, int count) { return true; }
        @Override public boolean isRtl(CharSequence cs, int start, int count) { return true; }
    };

    public static final TextDirectionHeuristic LTR = LTR_IMPL;
    public static final TextDirectionHeuristic RTL = RTL_IMPL;
    public static final TextDirectionHeuristic FIRSTSTRONG_LTR = LTR_IMPL;
    public static final TextDirectionHeuristic FIRSTSTRONG_RTL = RTL_IMPL;
    public static final TextDirectionHeuristic ANYRTL_LTR = LTR_IMPL;
    public static final TextDirectionHeuristic LOCALE = LTR_IMPL;
}

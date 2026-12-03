// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.text;

public interface TextDirectionHeuristic {
    boolean isRtl(char[] array, int start, int count);
    boolean isRtl(CharSequence cs, int start, int count);
}

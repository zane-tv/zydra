// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.text;

public interface GetChars extends CharSequence {
    void getChars(int start, int end, char[] dest, int destoff);
}

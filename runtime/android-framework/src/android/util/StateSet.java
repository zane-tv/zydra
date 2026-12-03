// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.util;

public class StateSet {
    public static final int[] WILD_CARD = new int[0];
    public static final int[] NOTHING = new int[] { 0 };

    public static boolean isWildCard(int[] stateSetOrSpec) {
        return stateSetOrSpec == null || stateSetOrSpec.length == 0 || stateSetOrSpec[0] == 0;
    }

    public static boolean stateSetMatches(int[] stateSpec, int[] stateSet) {
        if (stateSpec == null || stateSpec.length == 0) return true;
        if (stateSet == null) stateSet = WILD_CARD;
        for (int spec : stateSpec) {
            if (spec == 0) return true;
            boolean mustMatch = spec > 0;
            int target = Math.abs(spec);
            boolean found = false;
            for (int s : stateSet) {
                if (s == target) { found = true; break; }
            }
            if (mustMatch != found) return false;
        }
        return true;
    }

    public static boolean stateSetMatches(int[] stateSpec, int state) {
        return stateSetMatches(stateSpec, new int[] { state });
    }
}

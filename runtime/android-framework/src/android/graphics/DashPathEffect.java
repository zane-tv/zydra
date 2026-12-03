// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics;

public class DashPathEffect extends PathEffect {
    public final float[] intervals;
    public final float phase;
    public DashPathEffect(float[] intervals, float phase) {
        this.intervals = intervals; this.phase = phase;
    }
}

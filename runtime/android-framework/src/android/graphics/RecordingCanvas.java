// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics;

public final class RecordingCanvas extends Canvas {
    public RecordingCanvas(Bitmap target) {
        super(target);
    }
    @Override
    public boolean isHardwareAccelerated() { return true; }
}

// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.util;

public final class SizeF {
    private final float mWidth;
    private final float mHeight;
    public SizeF(float width, float height) { this.mWidth = width; this.mHeight = height; }
    public float getWidth() { return mWidth; }
    public float getHeight() { return mHeight; }
    @Override public String toString() { return mWidth + "x" + mHeight; }
}

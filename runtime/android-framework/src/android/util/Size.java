// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.util;

public final class Size {
    private final int mWidth;
    private final int mHeight;
    public Size(int width, int height) { this.mWidth = width; this.mHeight = height; }
    public int getWidth() { return mWidth; }
    public int getHeight() { return mHeight; }
    @Override public boolean equals(Object o) { return (o instanceof Size s) && s.mWidth == mWidth && s.mHeight == mHeight; }
    @Override public int hashCode() { return mWidth * 31 + mHeight; }
    @Override public String toString() { return mWidth + "x" + mHeight; }
}

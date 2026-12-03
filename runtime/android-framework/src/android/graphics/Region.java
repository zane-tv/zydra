// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics;

public class Region {
    public enum Op { DIFFERENCE, INTERSECT, UNION, XOR, REVERSE_DIFFERENCE, REPLACE }

    private final Rect bounds = new Rect();
    public Region() {}
    public Region(Rect r) { if (r != null) bounds.set(r); }
    public Region(int left, int top, int right, int bottom) { bounds.set(left, top, right, bottom); }
    public boolean set(Rect r) { if (r != null) bounds.set(r); return !bounds.isEmpty(); }
    public Rect getBounds() { return new Rect(bounds); }
    public boolean isEmpty() { return bounds.isEmpty(); }
    public boolean contains(int x, int y) { return bounds.contains(x, y); }
}

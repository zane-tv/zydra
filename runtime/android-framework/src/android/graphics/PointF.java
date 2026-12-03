// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics;

import android.os.Parcel;
import android.os.Parcelable;

public class PointF implements Parcelable {
    public float x;
    public float y;
    public PointF() {}
    public PointF(float x, float y) { this.x = x; this.y = y; }
    public PointF(Point p) { if (p != null) { this.x = p.x; this.y = p.y; } }
    public PointF(PointF p) { if (p != null) { this.x = p.x; this.y = p.y; } }
    public final void set(float x, float y) { this.x = x; this.y = y; }
    public final void set(PointF p) { this.x = p.x; this.y = p.y; }
    public final void negate() { x = -x; y = -y; }
    public final void offset(float dx, float dy) { x += dx; y += dy; }
    public final float length() { return length(x, y); }
    public static float length(float x, float y) { return (float) Math.hypot(x, y); }
    @Override public int describeContents() { return 0; }
    @Override public void writeToParcel(Parcel out, int flags) { out.writeFloat(x); out.writeFloat(y); }
}

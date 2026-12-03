// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.widget;

import android.content.Context;
import android.graphics.Canvas;

public class EdgeEffect {
    private boolean finished = true;
    private float distance = 0f;
    private int color = 0x66333333;

    public EdgeEffect(Context context) {}
    public EdgeEffect(Context context, android.util.AttributeSet attrs) {}
    public void setSize(int width, int height) {}
    public boolean isFinished() { return finished; }
    public void finish() { finished = true; distance = 0f; }
    public void onPull(float deltaDistance) { distance = Math.max(0f, distance + deltaDistance); }
    public void onPull(float deltaDistance, float displacement) { onPull(deltaDistance); }
    public float onPullDistance(float deltaDistance, float displacement) { onPull(deltaDistance); return deltaDistance; }
    public float getDistance() { return distance; }
    public void onRelease() { finished = true; distance = 0f; }
    public void onAbsorb(int velocity) { finished = true; }
    public void setColor(int color) { this.color = color; }
    public int getColor() { return color; }
    public boolean draw(Canvas canvas) { return false; }
}

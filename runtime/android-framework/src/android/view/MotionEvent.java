// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view;

import android.graphics.Matrix;

public final class MotionEvent extends InputEvent {
    public static final int ACTION_MASK = 0xff;
    public static final int ACTION_DOWN = 0;
    public static final int ACTION_UP = 1;
    public static final int ACTION_MOVE = 2;
    public static final int ACTION_CANCEL = 3;
    public static final int ACTION_OUTSIDE = 4;
    public static final int ACTION_POINTER_DOWN = 5;
    public static final int ACTION_POINTER_UP = 6;
    public static final int ACTION_HOVER_MOVE = 7;
    public static final int ACTION_SCROLL = 8;
    public static final int ACTION_HOVER_ENTER = 9;
    public static final int ACTION_HOVER_EXIT = 10;
    public static final int ACTION_POINTER_INDEX_SHIFT = 8;
    public static final int TOOL_TYPE_FINGER = 1;
    public static final int TOOL_TYPE_MOUSE = 3;
    public static final int AXIS_X = 0;
    public static final int AXIS_Y = 1;
    public static final int AXIS_VSCROLL = 9;
    public static final int AXIS_HSCROLL = 10;

    public static final class PointerCoords {
        public float x, y, pressure = 1f, size = 1f, touchMajor, touchMinor, toolMajor, toolMinor, orientation;
        public void clear() { x = y = touchMajor = touchMinor = toolMajor = toolMinor = orientation = 0f; pressure = size = 1f; }
    }

    public static final class PointerProperties {
        public int id;
        public int toolType = TOOL_TYPE_FINGER;
        public void clear() { id = 0; toolType = TOOL_TYPE_FINGER; }
    }

    private long downTime;
    private long eventTime;
    private int action;
    private float x;
    private float y;
    private float rawX;
    private float rawY;
    private int metaState;
    private int source = 0x1002; // SOURCE_TOUCHSCREEN
    private int buttonState;

    private MotionEvent() {}

    public static MotionEvent obtain(long downTime, long eventTime, int action, float x, float y, int metaState) {
        MotionEvent ev = new MotionEvent();
        ev.downTime = downTime;
        ev.eventTime = eventTime;
        ev.action = action;
        ev.x = x;
        ev.y = y;
        ev.rawX = x;
        ev.rawY = y;
        ev.metaState = metaState;
        return ev;
    }

    public static MotionEvent obtain(MotionEvent o) {
        MotionEvent ev = obtain(o.downTime, o.eventTime, o.action, o.x, o.y, o.metaState);
        ev.rawX = o.rawX;
        ev.rawY = o.rawY;
        ev.source = o.source;
        ev.buttonState = o.buttonState;
        return ev;
    }

    public static MotionEvent obtainNoHistory(MotionEvent o) { return obtain(o); }
    public void recycle() {}

    public int getAction() { return action; }
    public int getActionMasked() { return action & ACTION_MASK; }
    public int getActionIndex() { return (action >> ACTION_POINTER_INDEX_SHIFT) & 0xff; }
    public void setAction(int action) { this.action = action; }
    public long getDownTime() { return downTime; }
    @Override public long getEventTime() { return eventTime; }
    @Override public int getDeviceId() { return 0; }
    @Override public int getSource() { return source; }
    public void setSource(int source) { this.source = source; }
    public int getMetaState() { return metaState; }
    public int getButtonState() { return buttonState; }
    public int getActionButton() { return buttonState; }
    public int getPointerCount() { return 1; }
    public int getPointerId(int pointerIndex) { return 0; }
    public int findPointerIndex(int pointerId) { return pointerId == 0 ? 0 : -1; }
    public int getToolType(int pointerIndex) { return TOOL_TYPE_FINGER; }
    public float getX() { return x; }
    public float getY() { return y; }
    public float getX(int pointerIndex) { return x; }
    public float getY(int pointerIndex) { return y; }
    public float getRawX() { return rawX; }
    public float getRawY() { return rawY; }
    public float getRawX(int pointerIndex) { return rawX; }
    public float getRawY(int pointerIndex) { return rawY; }
    public float getPressure() { return 1f; }
    public float getPressure(int pointerIndex) { return 1f; }
    public float getSize() { return 1f; }
    public float getAxisValue(int axis) { return axis == AXIS_X ? x : (axis == AXIS_Y ? y : 0f); }
    public float getAxisValue(int axis, int pointerIndex) { return getAxisValue(axis); }
    public int getHistorySize() { return 0; }
    public long getHistoricalEventTime(int pos) { return eventTime; }
    public float getHistoricalX(int pointerIndex, int pos) { return x; }
    public float getHistoricalY(int pointerIndex, int pos) { return y; }
    public void offsetLocation(float deltaX, float deltaY) { x += deltaX; y += deltaY; }
    public void setLocation(float x, float y) { this.x = x; this.y = y; }
    public void transform(Matrix matrix) {
        if (matrix != null) {
            float[] pts = { x, y };
            matrix.mapPoints(pts);
            x = pts[0]; y = pts[1];
        }
    }
    public int getClassification() { return 0; }
    public int getFlags() { return 0; }
}

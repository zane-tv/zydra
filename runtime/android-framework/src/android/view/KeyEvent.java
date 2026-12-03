// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view;

public class KeyEvent extends InputEvent {
    public static final int ACTION_DOWN = 0;
    public static final int ACTION_UP = 1;
    public static final int ACTION_MULTIPLE = 2;
    public static final int KEYCODE_UNKNOWN = 0;
    public static final int KEYCODE_HOME = 3;
    public static final int KEYCODE_BACK = 4;
    public static final int KEYCODE_0 = 7;
    public static final int KEYCODE_1 = 8;
    public static final int KEYCODE_2 = 9;
    public static final int KEYCODE_3 = 10;
    public static final int KEYCODE_4 = 11;
    public static final int KEYCODE_5 = 12;
    public static final int KEYCODE_6 = 13;
    public static final int KEYCODE_7 = 14;
    public static final int KEYCODE_8 = 15;
    public static final int KEYCODE_9 = 16;
    public static final int KEYCODE_DPAD_UP = 19;
    public static final int KEYCODE_DPAD_DOWN = 20;
    public static final int KEYCODE_DPAD_LEFT = 21;
    public static final int KEYCODE_DPAD_RIGHT = 22;
    public static final int KEYCODE_DPAD_CENTER = 23;
    public static final int KEYCODE_VOLUME_UP = 24;
    public static final int KEYCODE_VOLUME_DOWN = 25;
    public static final int KEYCODE_POWER = 26;
    public static final int KEYCODE_A = 29;
    public static final int KEYCODE_Z = 54;
    public static final int KEYCODE_TAB = 61;
    public static final int KEYCODE_SPACE = 62;
    public static final int KEYCODE_ENTER = 66;
    public static final int KEYCODE_DEL = 67;
    public static final int KEYCODE_MENU = 82;
    public static final int KEYCODE_ESCAPE = 111;
    public static final int KEYCODE_APP_SWITCH = 187;

    public interface Callback {
        boolean onKeyDown(int keyCode, KeyEvent event);
        boolean onKeyLongPress(int keyCode, KeyEvent event);
        boolean onKeyUp(int keyCode, KeyEvent event);
        boolean onKeyMultiple(int keyCode, int count, KeyEvent event);
    }

    private final int action;
    private final int keyCode;
    private final int metaState;
    private final long eventTime;

    public KeyEvent(int action, int code) {
        this(android.os.SystemClock.uptimeMillis(), android.os.SystemClock.uptimeMillis(), action, code, 0, 0);
    }

    public KeyEvent(long downTime, long eventTime, int action, int code, int repeat) {
        this(downTime, eventTime, action, code, repeat, 0);
    }

    public KeyEvent(long downTime, long eventTime, int action, int code, int repeat, int metaState) {
        this.eventTime = eventTime;
        this.action = action;
        this.keyCode = code;
        this.metaState = metaState;
    }

    public int getAction() { return action; }
    public int getKeyCode() { return keyCode; }
    public int getMetaState() { return metaState; }
    public int getRepeatCount() { return 0; }
    public int getUnicodeChar() { return getUnicodeChar(metaState); }
    public int getUnicodeChar(int metaState) {
        if (keyCode >= KEYCODE_A && keyCode <= KEYCODE_Z) return 'a' + (keyCode - KEYCODE_A);
        if (keyCode >= KEYCODE_0 && keyCode <= KEYCODE_9) return '0' + (keyCode - KEYCODE_0);
        if (keyCode == KEYCODE_SPACE) return ' ';
        if (keyCode == KEYCODE_ENTER) return '\n';
        return 0;
    }
    public boolean isShiftPressed() { return false; }
    public boolean isCtrlPressed() { return false; }
    public boolean isAltPressed() { return false; }
    public boolean isMetaPressed() { return false; }
    public boolean hasNoModifiers() { return metaState == 0; }
    @Override public int getDeviceId() { return 0; }
    @Override public int getSource() { return 0x101; }
    @Override public long getEventTime() { return eventTime; }
}

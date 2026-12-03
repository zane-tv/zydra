// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view;

public final class InputDevice {
    public static final int SOURCE_UNKNOWN = 0x00000000;
    public static final int SOURCE_CLASS_BUTTON = 0x00000001;
    public static final int SOURCE_CLASS_POINTER = 0x00000002;
    public static final int SOURCE_KEYBOARD = 0x00000101;
    public static final int SOURCE_TOUCHSCREEN = 0x00001002;
    public static final int SOURCE_MOUSE = 0x00002002;
    public static final int SOURCE_STYLUS = 0x00004002;
    public static final int SOURCE_ROTARY_ENCODER = 0x00400000;

    public static InputDevice getDevice(int id) { return new InputDevice(); }
    public static int[] getDeviceIds() { return new int[] { 0 }; }
    public int getId() { return 0; }
    public String getName() { return "Zydra Touch"; }
    public int getSources() { return SOURCE_TOUCHSCREEN | SOURCE_KEYBOARD; }
    public boolean supportsSource(int source) { return (getSources() & source) == source; }
}

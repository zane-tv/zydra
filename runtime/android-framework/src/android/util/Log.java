// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.util;

import com.zydra.runtime.ZydraRuntimeBridge;
import java.io.PrintWriter;
import java.io.StringWriter;

public final class Log {
    public static final int VERBOSE = 2;
    public static final int DEBUG = 3;
    public static final int INFO = 4;
    public static final int WARN = 5;
    public static final int ERROR = 6;
    public static final int ASSERT = 7;

    private Log() {}

    public static int v(String tag, String msg) { return emit("V", tag, msg, null); }
    public static int v(String tag, String msg, Throwable tr) { return emit("V", tag, msg, tr); }
    public static int d(String tag, String msg) { return emit("D", tag, msg, null); }
    public static int d(String tag, String msg, Throwable tr) { return emit("D", tag, msg, tr); }
    public static int i(String tag, String msg) { return emit("I", tag, msg, null); }
    public static int i(String tag, String msg, Throwable tr) { return emit("I", tag, msg, tr); }
    public static int w(String tag, String msg) { return emit("W", tag, msg, null); }
    public static int w(String tag, String msg, Throwable tr) { return emit("W", tag, msg, tr); }
    public static int w(String tag, Throwable tr) { return emit("W", tag, "", tr); }
    public static int e(String tag, String msg) { return emit("E", tag, msg, null); }
    public static int e(String tag, String msg, Throwable tr) { return emit("E", tag, msg, tr); }
    public static int wtf(String tag, String msg) { return emit("E", tag, msg, null); }
    public static int wtf(String tag, Throwable tr) { return emit("E", tag, "", tr); }
    public static int wtf(String tag, String msg, Throwable tr) { return emit("E", tag, msg, tr); }
    public static int println(int priority, String tag, String msg) {
        String lvl = switch (priority) {
            case VERBOSE -> "V";
            case DEBUG -> "D";
            case INFO -> "I";
            case WARN -> "W";
            default -> "E";
        };
        return emit(lvl, tag, msg, null);
    }

    public static boolean isLoggable(String tag, int level) { return level >= INFO; }

    public static String getStackTraceString(Throwable tr) {
        if (tr == null) return "";
        StringWriter sw = new StringWriter();
        tr.printStackTrace(new PrintWriter(sw));
        return sw.toString();
    }

    private static int emit(String level, String tag, String msg, Throwable tr) {
        String full = msg != null ? msg : "";
        if (tr != null) {
            full = full.isEmpty() ? getStackTraceString(tr) : full + "\n" + getStackTraceString(tr);
        }
        ZydraRuntimeBridge b = ZydraRuntimeBridge.get();
        if (b != null) {
            b.emitLog(level, tag != null ? tag : "Android", full);
        }
        return full.length();
    }
}

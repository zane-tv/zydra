// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.os;

public class Process {
    public static final int THREAD_PRIORITY_DEFAULT = 0;
    public static final int THREAD_PRIORITY_LOWEST = 19;
    public static final int THREAD_PRIORITY_BACKGROUND = 10;
    public static final int THREAD_PRIORITY_FOREGROUND = -2;
    public static final int THREAD_PRIORITY_DISPLAY = -4;
    public static final int THREAD_PRIORITY_URGENT_DISPLAY = -8;
    public static final int THREAD_PRIORITY_AUDIO = -16;
    public static final int THREAD_PRIORITY_URGENT_AUDIO = -19;
    public static final int THREAD_PRIORITY_MORE_FAVORABLE = -1;
    public static final int THREAD_PRIORITY_LESS_FAVORABLE = 1;
    public static final int FIRST_APPLICATION_UID = 10000;
    public static final int SYSTEM_UID = 1000;
    public static final int ROOT_UID = 0;
    public static final int INVALID_UID = -1;

    private static final long START_UPTIME = SystemClock.uptimeMillis();

    public static int myPid() {
        return (int) ProcessHandle.current().pid();
    }

    public static int myTid() {
        return (int) Thread.currentThread().threadId();
    }

    public static int myUid() {
        return FIRST_APPLICATION_UID;
    }

    public static UserHandle myUserHandle() {
        return UserHandle.getUserHandleForUid(myUid());
    }

    public static boolean is64Bit() {
        return true;
    }

    public static long getStartUptimeMillis() {
        return START_UPTIME;
    }

    public static long getStartElapsedRealtime() {
        return START_UPTIME;
    }

    public static long getElapsedCpuTime() {
        return SystemClock.uptimeMillis() - START_UPTIME;
    }

    public static void setThreadPriority(int priority) {}
    public static void setThreadPriority(int tid, int priority) {}
    public static int getThreadPriority(int tid) { return 0; }
    public static void killProcess(int pid) {}
    public static void sendSignal(int pid, int signal) {}
}

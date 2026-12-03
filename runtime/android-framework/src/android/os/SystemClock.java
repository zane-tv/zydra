// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.os;

public final class SystemClock {
    private static final long BOOT_NANOS = System.nanoTime();

    private SystemClock() {}

    public static long uptimeMillis() {
        return (System.nanoTime() - BOOT_NANOS) / 1_000_000L;
    }

    public static long uptimeNanos() {
        return System.nanoTime() - BOOT_NANOS;
    }

    public static long elapsedRealtime() {
        return uptimeMillis();
    }

    public static long elapsedRealtimeNanos() {
        return uptimeNanos();
    }

    public static long currentThreadTimeMillis() {
        return uptimeMillis();
    }

    public static void sleep(long ms) {
        try {
            Thread.sleep(Math.max(0L, ms));
        } catch (InterruptedException ignored) {}
    }

    public static boolean setCurrentTimeMillis(long millis) {
        return false;
    }
}

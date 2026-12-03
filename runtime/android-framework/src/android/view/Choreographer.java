// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view;

import android.os.SystemClock;
import java.util.*;

public final class Choreographer {
    public interface FrameCallback {
        void doFrame(long frameTimeNanos);
    }

    private static final Choreographer INSTANCE = new Choreographer();

    private static final class Entry {
        final FrameCallback callback;
        final long dueMs;
        Entry(FrameCallback cb, long dueMs) { this.callback = cb; this.dueMs = dueMs; }
    }

    private final List<Entry> callbacks = new ArrayList<>();

    private Choreographer() {}

    public static Choreographer getInstance() { return INSTANCE; }

    public synchronized void postFrameCallback(FrameCallback callback) {
        postFrameCallbackDelayed(callback, 0);
    }

    public synchronized void postFrameCallbackDelayed(FrameCallback callback, long delayMillis) {
        if (callback == null) return;
        callbacks.add(new Entry(callback, SystemClock.uptimeMillis() + Math.max(0L, delayMillis)));
    }

    public synchronized void removeFrameCallback(FrameCallback callback) {
        callbacks.removeIf(e -> e.callback == callback);
    }

    public int dispatchFrame(long frameTimeNanos) {
        long nowMs = SystemClock.uptimeMillis();
        List<FrameCallback> ready = new ArrayList<>();
        synchronized (this) {
            Iterator<Entry> it = callbacks.iterator();
            while (it.hasNext()) {
                Entry e = it.next();
                if (e.dueMs <= nowMs) {
                    ready.add(e.callback);
                    it.remove();
                }
            }
        }
        for (FrameCallback cb : ready) {
            try {
                cb.doFrame(frameTimeNanos);
            } catch (Throwable t) {
                android.util.Log.e("Choreographer", "FrameCallback error", t);
            }
        }
        return ready.size();
    }
}

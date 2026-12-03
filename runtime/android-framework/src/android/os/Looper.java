// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.os;

public final class Looper {
    private static final ThreadLocal<Looper> sThreadLocal = new ThreadLocal<>();
    private static volatile Looper sMainLooper;

    final MessageQueue mQueue;
    final Thread mThread;

    private Looper() {
        this.mQueue = new MessageQueue();
        this.mThread = Thread.currentThread();
    }

    public static void prepare() {
        if (sThreadLocal.get() == null) {
            sThreadLocal.set(new Looper());
        }
    }

    public static void prepareMainLooper() {
        prepare();
        synchronized (Looper.class) {
            if (sMainLooper == null) {
                sMainLooper = myLooper();
            }
        }
    }

    public static Looper getMainLooper() {
        if (sMainLooper == null) {
            prepareMainLooper();
        }
        return sMainLooper;
    }

    public static Looper myLooper() {
        Looper l = sThreadLocal.get();
        if (l == null && sMainLooper != null && Thread.currentThread() == sMainLooper.mThread) {
            return sMainLooper;
        }
        return l;
    }

    public static MessageQueue myQueue() {
        Looper l = myLooper();
        return l != null ? l.mQueue : getMainLooper().mQueue;
    }

    public boolean isCurrentThread() {
        return Thread.currentThread() == mThread;
    }

    public Thread getThread() {
        return mThread;
    }

    public MessageQueue getQueue() {
        return mQueue;
    }

    /** Drain all messages due at or before now, returning count processed. */
    public int drainDueMessages(int maxCount) {
        int count = 0;
        while (count < maxCount) {
            Message msg = mQueue.pollDue();
            if (msg == null) break;
            count++;
            try {
                if (msg.target != null) {
                    msg.target.dispatchMessage(msg);
                } else if (msg.callback != null) {
                    msg.callback.run();
                }
            } catch (Throwable t) {
                com.zydra.runtime.ZydraRuntimeBridge b = com.zydra.runtime.ZydraRuntimeBridge.get();
                if (b != null) {
                    b.emitLog("E", "Looper", "Exception dispatching message: " + t);
                }
            }
        }
        return count;
    }

    public static void loop() {
        Looper me = myLooper();
        if (me == null) {
            prepare();
            me = myLooper();
        }
        while (!me.mQueue.isQuit()) {
            Message msg = me.mQueue.takeNext();
            if (msg == null) break;
            try {
                if (msg.target != null) {
                    msg.target.dispatchMessage(msg);
                } else if (msg.callback != null) {
                    msg.callback.run();
                }
            } catch (Throwable ignored) {}
        }
    }

    public void quit() {
        mQueue.quit();
    }

    public void quitSafely() {
        mQueue.quit();
    }
}

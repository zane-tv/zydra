// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.os;

public class HandlerThread extends Thread {
    private volatile Looper mLooper;

    public HandlerThread(String name) { super(name); setDaemon(true); }
    public HandlerThread(String name, int priority) { super(name); setDaemon(true); }

    protected void onLooperPrepared() {}

    @Override
    public void run() {
        Looper.prepare();
        synchronized (this) {
            mLooper = Looper.myLooper();
            notifyAll();
        }
        onLooperPrepared();
        Looper.loop();
    }

    public Looper getLooper() {
        if (!isAlive()) return null;
        synchronized (this) {
            while (isAlive() && mLooper == null) {
                try { wait(20); } catch (InterruptedException ignored) {}
            }
        }
        return mLooper;
    }

    public boolean quit() {
        Looper l = getLooper();
        if (l != null) { l.quit(); return true; }
        return false;
    }

    public boolean quitSafely() { return quit(); }
}

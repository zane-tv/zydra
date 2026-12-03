// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.os;

import java.util.*;

public final class MessageQueue {
    public interface IdleHandler {
        boolean queueIdle();
    }

    private final PriorityQueue<Message> queue = new PriorityQueue<>(
            Comparator.comparingLong((Message m) -> m.when).thenComparingLong(m -> m.seq));
    private final List<IdleHandler> idleHandlers = new ArrayList<>();
    private long nextSeq = 0;
    private volatile boolean quit = false;

    synchronized boolean enqueueMessage(Message msg, long when) {
        if (quit) return false;
        msg.when = when;
        msg.seq = nextSeq++;
        queue.add(msg);
        notifyAll();
        return true;
    }

    synchronized Message pollDue() {
        long now = SystemClock.uptimeMillis();
        Message head = queue.peek();
        if (head != null && head.when <= now) {
            return queue.poll();
        }
        return null;
    }

    synchronized Message takeNext() {
        while (!quit) {
            Message head = queue.peek();
            if (head == null) {
                try { wait(50); } catch (InterruptedException e) { return null; }
                continue;
            }
            long delay = head.when - SystemClock.uptimeMillis();
            if (delay <= 0) {
                return queue.poll();
            }
            try { wait(Math.min(delay, 50)); } catch (InterruptedException e) { return null; }
        }
        return null;
    }

    public synchronized boolean isIdle() {
        Message head = queue.peek();
        return head == null || head.when > SystemClock.uptimeMillis();
    }

    public synchronized void addIdleHandler(IdleHandler handler) {
        if (handler != null) idleHandlers.add(handler);
    }

    public synchronized void removeIdleHandler(IdleHandler handler) {
        idleHandlers.remove(handler);
    }

    synchronized void removeCallbacks(Handler target, Runnable r, Object token) {
        queue.removeIf(m -> m.target == target
                && (r == null || m.callback == r)
                && (token == null || m.obj == token));
    }

    synchronized void removeMessages(Handler target, int what, Object obj) {
        queue.removeIf(m -> m.target == target
                && m.what == what
                && (obj == null || m.obj == obj));
    }

    synchronized void removeCallbacksAndMessages(Handler target, Object token) {
        queue.removeIf(m -> m.target == target && (token == null || m.obj == token));
    }

    synchronized boolean hasMessages(Handler target, int what, Object obj) {
        for (Message m : queue) {
            if (m.target == target && m.what == what && (obj == null || m.obj == obj)) return true;
        }
        return false;
    }

    synchronized boolean hasCallbacks(Handler target, Runnable r) {
        for (Message m : queue) {
            if (m.target == target && m.callback == r) return true;
        }
        return false;
    }

    synchronized void quit() {
        quit = true;
        notifyAll();
    }

    boolean isQuit() {
        return quit;
    }
}

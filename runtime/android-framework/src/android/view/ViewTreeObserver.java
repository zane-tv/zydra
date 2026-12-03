// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.view;

import java.util.*;

public final class ViewTreeObserver {
    public interface OnGlobalLayoutListener { void onGlobalLayout(); }
    public interface OnPreDrawListener { boolean onPreDraw(); }
    public interface OnDrawListener { void onDraw(); }
    public interface OnScrollChangedListener { void onScrollChanged(); }
    public interface OnTouchModeChangeListener { void onTouchModeChanged(boolean isInTouchMode); }
    public interface OnGlobalFocusChangeListener { void onGlobalFocusChanged(View oldFocus, View newFocus); }
    public interface OnWindowFocusChangeListener { void onWindowFocusChanged(boolean hasFocus); }
    public interface OnWindowAttachListener { void onWindowAttached(); void onWindowDetached(); }

    private final List<OnGlobalLayoutListener> globalLayoutListeners = new ArrayList<>();
    private final List<OnPreDrawListener> preDrawListeners = new ArrayList<>();
    private final List<OnDrawListener> drawListeners = new ArrayList<>();
    private final List<OnScrollChangedListener> scrollListeners = new ArrayList<>();
    private final List<OnTouchModeChangeListener> touchModeListeners = new ArrayList<>();
    private final List<OnGlobalFocusChangeListener> focusListeners = new ArrayList<>();
    private final List<OnWindowFocusChangeListener> windowFocusListeners = new ArrayList<>();

    public boolean isAlive() { return true; }
    public void addOnGlobalLayoutListener(OnGlobalLayoutListener l) { if (l != null) globalLayoutListeners.add(l); }
    public void removeOnGlobalLayoutListener(OnGlobalLayoutListener l) { globalLayoutListeners.remove(l); }
    public void removeGlobalOnLayoutListener(OnGlobalLayoutListener l) { globalLayoutListeners.remove(l); }
    public void addOnPreDrawListener(OnPreDrawListener l) { if (l != null) preDrawListeners.add(l); }
    public void removeOnPreDrawListener(OnPreDrawListener l) { preDrawListeners.remove(l); }
    public void addOnDrawListener(OnDrawListener l) { if (l != null) drawListeners.add(l); }
    public void removeOnDrawListener(OnDrawListener l) { drawListeners.remove(l); }
    public void addOnScrollChangedListener(OnScrollChangedListener l) { if (l != null) scrollListeners.add(l); }
    public void removeOnScrollChangedListener(OnScrollChangedListener l) { scrollListeners.remove(l); }
    public void addOnTouchModeChangeListener(OnTouchModeChangeListener l) { if (l != null) touchModeListeners.add(l); }
    public void removeOnTouchModeChangeListener(OnTouchModeChangeListener l) { touchModeListeners.remove(l); }
    public void addOnGlobalFocusChangeListener(OnGlobalFocusChangeListener l) { if (l != null) focusListeners.add(l); }
    public void removeOnGlobalFocusChangeListener(OnGlobalFocusChangeListener l) { focusListeners.remove(l); }
    public void addOnWindowFocusChangeListener(OnWindowFocusChangeListener l) { if (l != null) windowFocusListeners.add(l); }
    public void removeOnWindowFocusChangeListener(OnWindowFocusChangeListener l) { windowFocusListeners.remove(l); }

    public void dispatchOnGlobalLayout() {
        for (OnGlobalLayoutListener l : new ArrayList<>(globalLayoutListeners)) {
            try { l.onGlobalLayout(); } catch (Throwable ignored) {}
        }
    }

    public boolean dispatchOnPreDraw() {
        boolean cancel = false;
        for (OnPreDrawListener l : new ArrayList<>(preDrawListeners)) {
            try { if (!l.onPreDraw()) cancel = true; } catch (Throwable ignored) {}
        }
        return cancel;
    }

    public void dispatchOnDraw() {
        for (OnDrawListener l : new ArrayList<>(drawListeners)) {
            try { l.onDraw(); } catch (Throwable ignored) {}
        }
    }
}

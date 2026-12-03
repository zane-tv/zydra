// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package com.zydra.runtime;

import android.app.Activity;
import android.app.Application;
import android.content.ComponentName;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.os.Build;
import android.os.Looper;
import android.os.SystemClock;
import android.view.*;
import android.widget.TextView;
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.util.*;

/**
 * Headless OpenJDK ARM64 execution host for Zydra (Mac.apk-style VM-free runtime).
 *
 * Boots a converted APK's real {@link Application} and {@link Activity} inside HotSpot,
 * pumps Android's {@link Looper} and {@link Choreographer}, renders the live Android
 * {@link View} / Jetpack Compose {@link Canvas} hierarchy to PNG frames, and speaks
 * newline-delimited JSON over stdin/stdout to {@code zydra-worker}.
 */
public final class ZydraJvmHost {
    private static Activity activeActivity;
    private static Bitmap frameBuffer;
    private static Canvas frameCanvas;
    private static int width = 1080;
    private static int height = 2400;
    private static File frameOutFile;
    private static boolean pointerDown = false;
    private static long pointerDownTime = 0L;

    public static void main(String[] args) throws Exception {
        System.setProperty("java.awt.headless", "true");
        Thread.setDefaultUncaughtExceptionHandler((t, e) -> {
            System.err.println("[Uncaught:" + t.getName() + "] " + e);
            e.printStackTrace(System.err);
        });
        Map<String, String> opts = parseArgs(args);

        String instanceId = opts.getOrDefault("instance-id", "zydra-jvm");
        String pkg = opts.getOrDefault("package", "com.zydra.app");
        String activityCls = opts.getOrDefault("activity", "");
        String appCls = opts.getOrDefault("application", "");
        File apkFile = opts.containsKey("apk") ? new File(opts.get("apk")) : null;
        File rootfs = new File(opts.getOrDefault("rootfs", "/tmp/zydra-rootfs"));
        width = Integer.parseInt(opts.getOrDefault("width", "1080"));
        height = Integer.parseInt(opts.getOrDefault("height", "2400"));
        int dpi = Integer.parseInt(opts.getOrDefault("dpi", "420"));
        frameOutFile = opts.containsKey("frame-out") ? new File(opts.get("frame-out")) : null;
        boolean oneShot = opts.containsKey("oneshot");

        PrintStream ipcOut = System.out;
        // Redirect accidental System.out prints from app code to stderr so NDJSON stays pure.
        System.setOut(System.err);

        ZydraRuntimeBridge bridge = new ZydraRuntimeBridge(
                instanceId, pkg, activityCls, appCls, apkFile, rootfs,
                width, height, dpi,
                opts.get("model"), opts.get("manufacturer"), opts.get("brand"),
                opts.get("device"), opts.get("fingerprint"), opts.get("android-id"), opts.get("serial"),
                ipcOut);
        Build.refreshFromBridge();
        Looper.prepareMainLooper();

        ClassLoader cl = Thread.currentThread().getContextClassLoader();
        ZydraContextImpl baseCtx = new ZydraContextImpl(cl);

        // 0. Initialize manifest ContentProviders + well-known Jetpack/Compose providers before Application.onCreate()
        initProviders(cl, baseCtx, bridge, opts.get("providers"));

        // 1. Instantiate and boot real Application subclass if present
        Application app = null;
        if (appCls != null && !appCls.isEmpty()) {
            try {
                Class<?> c = Class.forName(appCls, true, cl);
                Object inst = c.getDeclaredConstructor().newInstance();
                if (inst instanceof Application a) {
                    app = a;
                    app.zydraAttach(baseCtx);
                    baseCtx.setApplication(app);
                    bridge.emitLog("I", "ZydraJvmHost", "Booting Application: " + appCls);
                    app.onCreate();
                }
            } catch (Throwable t) {
                bridge.emitLog("W", "ZydraJvmHost", "Application.onCreate warning (" + appCls + "): " + summarizeThrowable(t));
            }
        }
        if (app == null) {
            app = new Application();
            app.zydraAttach(baseCtx);
            baseCtx.setApplication(app);
        }

        // 2. Instantiate and boot real Activity subclass
        String bootError = null;
        if (activityCls != null && !activityCls.isEmpty()) {
            try {
                Class<?> c = Class.forName(activityCls, true, cl);
                Object inst = c.getDeclaredConstructor().newInstance();
                if (inst instanceof Activity act) {
                    activeActivity = act;
                    Intent launchIntent = new Intent(Intent.ACTION_MAIN);
                    launchIntent.addCategory(Intent.CATEGORY_LAUNCHER);
                    launchIntent.setComponent(new ComponentName(pkg, activityCls));
                    act.zydraAttach(baseCtx, app, new ComponentName(pkg, activityCls), launchIntent);
                    bridge.emitLog("I", "ZydraJvmHost", "Launching Activity: " + activityCls);
                    act.performCreate(null);
                    act.performStart();
                    act.performResume();
                    act.getWindow().getDecorView().dispatchAttachedToWindow();
                    act.getWindow().getDecorView().dispatchApplyWindowInsets(new WindowInsets());
                } else {
                    bootError = activityCls + " is not an android.app.Activity";
                }
            } catch (Throwable t) {
                bootError = summarizeThrowable(t);
                bridge.emitLog("E", "ZydraJvmHost", "Activity boot exception: " + bootError);
                t.printStackTrace(System.err);
            }
        }

        frameBuffer = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
        frameCanvas = new Canvas(frameBuffer);

        // Pump initial frames so Compose Recomposer / Splash animations settle.
        int frames = Integer.parseInt(opts.getOrDefault("pump-frames", "18"));
        pumpFrames(frames);
        byte[] png = renderFrameToPng();
        if (oneShot) {
            bridge.emitLog("D", "ZydraJvmHost", "ViewTree: " + dumpViewJson(activeActivity != null ? activeActivity.getWindow().getDecorView() : null));
        }

        if (frameOutFile != null && png != null) {
            if (frameOutFile.getParentFile() != null) frameOutFile.getParentFile().mkdirs();
            try (FileOutputStream fos = new FileOutputStream(frameOutFile)) {
                fos.write(png);
            }
        }

        String readyJson = "{\"event\":\"ready\",\"width\":" + width
                + ",\"height\":" + height
                + ",\"boot_error\":" + (bootError == null ? "null" : "\"" + ZydraRuntimeBridge.esc(bootError) + "\"")
                + ",\"png_base64\":\"" + (png != null ? Base64.getEncoder().encodeToString(png) : "") + "\"}";
        bridge.emitEventJson(readyJson);

        if (oneShot) return;

        // Interactive NDJSON loop on stdin
        BufferedReader reader = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
        String line;
        while ((line = reader.readLine()) != null) {
            String trimmed = line.trim();
            if (trimmed.isEmpty()) continue;
            String cmd = extractJsonString(trimmed, "cmd");
            if (cmd == null) {
                bridge.emitEventJson("{\"event\":\"ack\"}");
                continue;
            }
            try {
                switch (cmd) {
                    case "shutdown" -> {
                        if (activeActivity != null) {
                            try { activeActivity.performDestroy(); } catch (Throwable ignored) {}
                        }
                        bridge.emitEventJson("{\"event\":\"exited\"}");
                        return;
                    }
                    case "tap" -> {
                        float x = extractJsonFloat(trimmed, "x", 0f);
                        float y = extractJsonFloat(trimmed, "y", 0f);
                        dispatchTap(x, y);
                        pumpFrames(8, 16);
                        emitFrameEvent(bridge);
                    }
                    case "touch_down", "touch_move", "touch_up" -> {
                        float x = extractJsonFloat(trimmed, "x", 0f);
                        float y = extractJsonFloat(trimmed, "y", 0f);
                        int act = cmd.equals("touch_down") ? MotionEvent.ACTION_DOWN
                                : cmd.equals("touch_move") ? MotionEvent.ACTION_MOVE
                                : MotionEvent.ACTION_UP;
                        long now = SystemClock.uptimeMillis();
                        if (act == MotionEvent.ACTION_DOWN) {
                            pointerDown = true;
                            pointerDownTime = now;
                        } else if (act == MotionEvent.ACTION_UP) {
                            pointerDown = false;
                        }
                        if (activeActivity != null) {
                            MotionEvent ev = MotionEvent.obtain(pointerDownTime > 0 ? pointerDownTime : now, now, act, x, y, 0);
                            activeActivity.dispatchTouchEvent(ev);
                            ev.recycle();
                        }
                        if (act == MotionEvent.ACTION_UP) {
                            pumpFrames(6, 12);
                            emitFrameEvent(bridge);
                        } else {
                            pumpFrames(1, 0);
                            bridge.emitEventJson("{\"event\":\"frame\",\"width\":" + width + ",\"height\":" + height + ",\"png_base64\":\"\"}");
                        }
                    }
                    case "swipe" -> {
                        float x1 = extractJsonFloat(trimmed, "x1", 0f);
                        float y1 = extractJsonFloat(trimmed, "y1", 0f);
                        float x2 = extractJsonFloat(trimmed, "x2", 0f);
                        float y2 = extractJsonFloat(trimmed, "y2", 0f);
                        dispatchSwipe(x1, y1, x2, y2);
                        pumpFrames(8, 16);
                        emitFrameEvent(bridge);
                    }
                    case "back" -> {
                        if (activeActivity != null) {
                            try { activeActivity.onBackPressed(); } catch (Throwable ignored) {}
                        }
                        pumpFrames(6, 16);
                        emitFrameEvent(bridge);
                    }
                    case "key" -> {
                        int keycode = (int) extractJsonFloat(trimmed, "keycode", 0f);
                        if (activeActivity != null && keycode > 0) {
                            if (keycode == KeyEvent.KEYCODE_BACK) {
                                activeActivity.onBackPressed();
                            } else if (keycode == KeyEvent.KEYCODE_DEL && tryDeleteViaInputConnection()) {
                                // deleted via active Compose/IME InputConnection
                            } else {
                                activeActivity.dispatchKeyEvent(new KeyEvent(KeyEvent.ACTION_DOWN, keycode));
                                activeActivity.dispatchKeyEvent(new KeyEvent(KeyEvent.ACTION_UP, keycode));
                            }
                        }
                        pumpFrames(4, 12);
                        emitFrameEvent(bridge);
                    }
                    case "text" -> {
                        String txt = extractJsonString(trimmed, "text");
                        if (txt != null && !txt.isEmpty()) {
                            dispatchText(txt);
                        }
                        pumpFrames(4, 12);
                        emitFrameEvent(bridge);
                    }
                    case "resize" -> {
                        int nw = (int) extractJsonFloat(trimmed, "width", width);
                        int nh = (int) extractJsonFloat(trimmed, "height", height);
                        if (nw > 0 && nh > 0 && (nw != width || nh != height)) {
                            width = nw;
                            height = nh;
                            bridge.screenWidth = width;
                            bridge.screenHeight = height;
                            frameBuffer = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
                            frameCanvas = new Canvas(frameBuffer);
                        }
                        pumpFrames(4, 10);
                        emitFrameEvent(bridge);
                    }
                    case "capture_png" -> {
                        int n = (int) extractJsonFloat(trimmed, "pump", 3f);
                        long sleep = n > 6 ? 16L : 0L;
                        pumpFrames(Math.max(1, Math.min(n, 60)), sleep);
                        emitFrameEvent(bridge);
                    }
                    case "dump_ui_tree" -> {
                        String tree = dumpViewJson(activeActivity != null ? activeActivity.getWindow().getDecorView() : null);
                        bridge.emitEventJson("{\"event\":\"ui_tree\",\"tree\":" + tree + "}");
                    }
                    case "gps" -> {
                        bridge.gpsLat = extractJsonFloat(trimmed, "lat", (float) bridge.gpsLat);
                        bridge.gpsLon = extractJsonFloat(trimmed, "lon", (float) bridge.gpsLon);
                        bridge.emitEventJson("{\"event\":\"ack\"}");
                    }
                    default -> bridge.emitEventJson("{\"event\":\"ack\"}");
                }
            } catch (Throwable t) {
                bridge.emitLog("E", "ZydraJvmHost", "Command '" + cmd + "' failed: " + summarizeThrowable(t));
                t.printStackTrace(System.err);
                if (cmd.equals("dump_ui_tree")) {
                    bridge.emitEventJson("{\"event\":\"ui_tree\",\"tree\":" + dumpViewJson(null) + "}");
                } else if (cmd.equals("gps") || cmd.equals("shutdown")) {
                    bridge.emitEventJson("{\"event\":\"ack\"}");
                } else {
                    emitFrameEvent(bridge);
                }
            }
        }
    }

    private static void initProviders(ClassLoader cl, ZydraContextImpl ctx, ZydraRuntimeBridge bridge, String manifestProviders) {
        LinkedHashSet<String> providers = new LinkedHashSet<>();
        providers.add("org.jetbrains.compose.resources.AndroidContextProvider");
        if (manifestProviders != null && !manifestProviders.isEmpty()) {
            for (String p : manifestProviders.split(",")) {
                String t = p.trim();
                if (!t.isEmpty()) providers.add(t);
            }
        }
        for (String name : providers) {
            try {
                Class<?> c = Class.forName(name, true, cl);
                if (android.content.ContentProvider.class.isAssignableFrom(c)) {
                    android.content.ContentProvider p =
                            (android.content.ContentProvider) c.getDeclaredConstructor().newInstance();
                    android.content.pm.ProviderInfo pi = new android.content.pm.ProviderInfo();
                    pi.authority = ctx.getPackageName() + "." + c.getSimpleName();
                    pi.packageName = ctx.getPackageName();
                    p.attachInfo(ctx, pi);
                    bridge.emitLog("I", "ZydraJvmHost", "Initialized ContentProvider: " + name);
                }
            } catch (ClassNotFoundException ignored) {
            } catch (Throwable t) {
                bridge.emitLog("W", "ZydraJvmHost", "Provider init warning (" + name + "): " + summarizeThrowable(t));
            }
        }
    }

    private static Object resolveActiveInputConnection() {
        Object ic = android.view.inputmethod.InputMethodManager.zydraActiveConnection();
        if (ic != null) return ic;
        if (activeActivity == null) return null;
        return findInputConnectionInTree(activeActivity.getWindow().getDecorView());
    }

    private static Object findInputConnectionInTree(View v) {
        if (v == null) return null;
        try {
            Object ic = v.onCreateInputConnection(new android.view.inputmethod.EditorInfo());
            if (ic != null) return ic;
        } catch (Throwable t) {
            ZydraRuntimeBridge b = ZydraRuntimeBridge.get();
            if (b != null) b.emitLog("W", "ZydraJvmHost", "onCreateInputConnection(" + v.getClass().getSimpleName() + "): " + summarizeThrowable(t));
        }
        if (v instanceof ViewGroup vg) {
            for (int i = 0; i < vg.getChildCount(); i++) {
                Object found = findInputConnectionInTree(vg.getChildAt(i));
                if (found != null) return found;
            }
        }
        return null;
    }

    private static boolean tryDeleteViaInputConnection() {
        Object ic = resolveActiveInputConnection();
        if (ic instanceof android.view.inputmethod.InputConnection conn) {
            return conn.deleteSurroundingText(1, 0);
        }
        if (ic == null) return false;
        try {
            java.lang.reflect.Method m = ic.getClass().getMethod("deleteSurroundingText", int.class, int.class);
            m.setAccessible(true);
            m.invoke(ic, 1, 0);
            return true;
        } catch (Throwable ignored) {
            return false;
        }
    }

    private static void dispatchText(String text) {
        if (activeActivity == null) return;
        // 1. Active Jetpack Compose / IME InputConnection (e.g. OutlinedTextField / CoreTextField)
        Object ic = resolveActiveInputConnection();
        if (ic instanceof android.view.inputmethod.InputConnection conn) {
            conn.commitText(text, 1);
            return;
        }
        if (ic != null) {
            try {
                java.lang.reflect.Method m = ic.getClass().getMethod("commitText", CharSequence.class, int.class);
                m.setAccessible(true);
                m.invoke(ic, text, 1);
                return;
            } catch (Throwable ignored) {}
        }
        // 2. Classic Android EditText
        View decor = activeActivity.getWindow().getDecorView();
        android.widget.EditText et = findFocusedEditText(decor);
        if (et != null) {
            CharSequence cur = et.getText();
            et.setText((cur != null ? cur.toString() : "") + text);
            return;
        }
        // 3. Fallback: dispatch KeyEvents for ASCII characters
        for (int i = 0; i < text.length(); i++) {
            char ch = text.charAt(i);
            int kc = charToKeyCode(ch);
            if (kc != KeyEvent.KEYCODE_UNKNOWN) {
                activeActivity.dispatchKeyEvent(new KeyEvent(KeyEvent.ACTION_DOWN, kc));
                activeActivity.dispatchKeyEvent(new KeyEvent(KeyEvent.ACTION_UP, kc));
            }
        }
    }

    private static android.widget.EditText findFocusedEditText(View v) {
        if (v instanceof android.widget.EditText et && et.isFocused()) return et;
        if (v instanceof ViewGroup vg) {
            for (int i = 0; i < vg.getChildCount(); i++) {
                android.widget.EditText found = findFocusedEditText(vg.getChildAt(i));
                if (found != null) return found;
            }
        }
        return null;
    }

    private static int charToKeyCode(char ch) {
        if (ch >= 'a' && ch <= 'z') return KeyEvent.KEYCODE_A + (ch - 'a');
        if (ch >= 'A' && ch <= 'Z') return KeyEvent.KEYCODE_A + (ch - 'A');
        if (ch >= '0' && ch <= '9') return KeyEvent.KEYCODE_0 + (ch - '0');
        if (ch == ' ') return KeyEvent.KEYCODE_SPACE;
        if (ch == '\n') return KeyEvent.KEYCODE_ENTER;
        return KeyEvent.KEYCODE_UNKNOWN;
    }

    private static void pumpFrames(int count) {
        pumpFrames(count, 24);
    }

    private static void pumpFrames(int count, long sleepMs) {
        for (int i = 0; i < count; i++) {
            Looper.getMainLooper().drainDueMessages(512);
            Choreographer.getInstance().dispatchFrame(System.nanoTime());
            layoutActiveWindow();
            Looper.getMainLooper().drainDueMessages(512);
            if (i + 1 < count && sleepMs > 0) {
                try { Thread.sleep(sleepMs); } catch (InterruptedException ignored) {}
            }
        }
    }

    private static void layoutActiveWindow() {
        if (activeActivity == null) return;
        try {
            View decor = activeActivity.getWindow().getDecorView();
            int wSpec = View.MeasureSpec.makeMeasureSpec(width, View.MeasureSpec.EXACTLY);
            int hSpec = View.MeasureSpec.makeMeasureSpec(height, View.MeasureSpec.EXACTLY);
            decor.measure(wSpec, hSpec);
            decor.layout(0, 0, width, height);
            decor.getViewTreeObserver().dispatchOnGlobalLayout();
        } catch (Throwable t) {
            ZydraRuntimeBridge b = ZydraRuntimeBridge.get();
            if (b != null) b.emitLog("E", "ZydraJvmHost", "Layout exception: " + summarizeThrowable(t));
            t.printStackTrace(System.err);
        }
    }

    private static byte[] renderFrameToPng() {
        if (frameBuffer == null || frameCanvas == null) return null;
        frameBuffer.eraseColor(0xFFFFFFFF);
        if (activeActivity != null) {
            layoutActiveWindow();
            try {
                View decor = activeActivity.getWindow().getDecorView();
                decor.getViewTreeObserver().dispatchOnPreDraw();
                decor.draw(frameCanvas);
                decor.getViewTreeObserver().dispatchOnDraw();
            } catch (Throwable t) {
                ZydraRuntimeBridge b = ZydraRuntimeBridge.get();
                if (b != null) b.emitLog("E", "ZydraJvmHost", "Draw exception: " + summarizeThrowable(t));
                t.printStackTrace(System.err);
            }
        }
        ByteArrayOutputStream baos = new ByteArrayOutputStream(65536);
        frameBuffer.compress(Bitmap.CompressFormat.PNG, 100, baos);
        return baos.toByteArray();
    }

    private static void emitFrameEvent(ZydraRuntimeBridge bridge) {
        byte[] png = renderFrameToPng();
        String b64 = png != null ? Base64.getEncoder().encodeToString(png) : "";
        bridge.emitEventJson("{\"event\":\"frame\",\"width\":" + width + ",\"height\":" + height + ",\"png_base64\":\"" + b64 + "\"}");
    }

    private static void dispatchTap(float x, float y) {
        if (activeActivity == null) return;
        long now = SystemClock.uptimeMillis();
        if (pointerDown) {
            MotionEvent up = MotionEvent.obtain(pointerDownTime > 0 ? pointerDownTime : now, now, MotionEvent.ACTION_UP, x, y, 0);
            activeActivity.dispatchTouchEvent(up);
            up.recycle();
            pointerDown = false;
            return;
        }
        MotionEvent down = MotionEvent.obtain(now, now, MotionEvent.ACTION_DOWN, x, y, 0);
        activeActivity.dispatchTouchEvent(down);
        down.recycle();
        MotionEvent up = MotionEvent.obtain(now, now + 20, MotionEvent.ACTION_UP, x, y, 0);
        activeActivity.dispatchTouchEvent(up);
        up.recycle();
    }

    private static void dispatchSwipe(float x1, float y1, float x2, float y2) {
        if (activeActivity == null) return;
        long t0 = pointerDown && pointerDownTime > 0 ? pointerDownTime : SystemClock.uptimeMillis();
        if (!pointerDown) {
            MotionEvent down = MotionEvent.obtain(t0, t0, MotionEvent.ACTION_DOWN, x1, y1, 0);
            activeActivity.dispatchTouchEvent(down);
            down.recycle();
        }
        for (int step = 1; step <= 4; step++) {
            float f = step / 4.0f;
            float cx = x1 + (x2 - x1) * f;
            float cy = y1 + (y2 - y1) * f;
            MotionEvent mv = MotionEvent.obtain(t0, SystemClock.uptimeMillis() + step * 16L, MotionEvent.ACTION_MOVE, cx, cy, 0);
            activeActivity.dispatchTouchEvent(mv);
            mv.recycle();
        }
        MotionEvent up = MotionEvent.obtain(t0, SystemClock.uptimeMillis() + 80L, MotionEvent.ACTION_UP, x2, y2, 0);
        activeActivity.dispatchTouchEvent(up);
        up.recycle();
        pointerDown = false;
    }

    private static String dumpViewJson(View v) {
        if (v == null) {
            return "{\"class_name\":\"android.view.View\",\"bounds\":[0,0," + width + "," + height + "],\"clickable\":false,\"enabled\":true,\"focused\":false,\"children\":[]}";
        }
        int[] loc = new int[2];
        v.getLocationOnScreen(loc);
        StringBuilder sb = new StringBuilder();
        sb.append("{\"class_name\":\"").append(ZydraRuntimeBridge.esc(v.getClass().getName())).append("\"");
        if (v.getId() != View.NO_ID) {
            sb.append(",\"resource_id\":\"0x").append(Integer.toHexString(v.getId())).append("\"");
        }
        if (v instanceof TextView tv && tv.getText() != null && tv.getText().length() > 0) {
            sb.append(",\"text\":\"").append(ZydraRuntimeBridge.esc(tv.getText().toString())).append("\"");
        }
        if (v.getContentDescription() != null) {
            sb.append(",\"content_desc\":\"").append(ZydraRuntimeBridge.esc(v.getContentDescription().toString())).append("\"");
        }
        sb.append(",\"bounds\":[").append(loc[0]).append(",").append(loc[1]).append(",")
          .append(loc[0] + v.getWidth()).append(",").append(loc[1] + v.getHeight()).append("]");
        sb.append(",\"clickable\":").append(v.isClickable());
        sb.append(",\"enabled\":").append(v.isEnabled());
        sb.append(",\"focused\":").append(v.isFocused());
        sb.append(",\"children\":[");
        if (v instanceof ViewGroup vg) {
            for (int i = 0; i < vg.getChildCount(); i++) {
                if (i > 0) sb.append(',');
                sb.append(dumpViewJson(vg.getChildAt(i)));
            }
        }
        sb.append("]}");
        return sb.toString();
    }

    private static String summarizeThrowable(Throwable t) {
        StringWriter sw = new StringWriter();
        t.printStackTrace(new PrintWriter(sw));
        String full = sw.toString();
        String[] lines = full.split("\n");
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < Math.min(lines.length, 8); i++) {
            if (i > 0) sb.append(" | ");
            sb.append(lines[i].trim());
        }
        return sb.toString();
    }

    private static Map<String, String> parseArgs(String[] args) {
        Map<String, String> map = new LinkedHashMap<>();
        for (int i = 0; i < args.length; i++) {
            String a = args[i];
            if (a.startsWith("--")) {
                String key = a.substring(2);
                if (i + 1 < args.length && !args[i + 1].startsWith("--")) {
                    map.put(key, args[++i]);
                } else {
                    map.put(key, "true");
                }
            }
        }
        return map;
    }

    private static int findJsonValueStart(String json, String key) {
        String quoted = "\"" + key + "\"";
        int idx = 0;
        while ((idx = json.indexOf(quoted, idx)) >= 0) {
            int p = idx + quoted.length();
            while (p < json.length() && Character.isWhitespace(json.charAt(p))) p++;
            if (p < json.length() && json.charAt(p) == ':') {
                p++;
                while (p < json.length() && Character.isWhitespace(json.charAt(p))) p++;
                return p;
            }
            idx += quoted.length();
        }
        return -1;
    }

    private static String extractJsonString(String json, String key) {
        int p = findJsonValueStart(json, key);
        if (p < 0 || p >= json.length() || json.charAt(p) != '"') return null;
        p++;
        StringBuilder sb = new StringBuilder();
        while (p < json.length()) {
            char c = json.charAt(p++);
            if (c == '"') return sb.toString();
            if (c == '\\' && p < json.length()) {
                char n = json.charAt(p++);
                switch (n) {
                    case '"' -> sb.append('"');
                    case '\\' -> sb.append('\\');
                    case 'n' -> sb.append('\n');
                    case 'r' -> sb.append('\r');
                    case 't' -> sb.append('\t');
                    case 'u' -> {
                        if (p + 4 <= json.length()) {
                            try {
                                sb.append((char) Integer.parseInt(json.substring(p, p + 4), 16));
                                p += 4;
                            } catch (NumberFormatException ignored) {}
                        }
                    }
                    default -> sb.append(n);
                }
            } else {
                sb.append(c);
            }
        }
        return sb.toString();
    }

    private static float extractJsonFloat(String json, String key, float def) {
        int p = findJsonValueStart(json, key);
        if (p < 0) return def;
        int end = p;
        while (end < json.length() && "0123456789.-+eE".indexOf(json.charAt(end)) >= 0) end++;
        if (end == p) return def;
        try { return Float.parseFloat(json.substring(p, end)); }
        catch (Exception e) { return def; }
    }
}

// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package com.zydra.runtime;

import java.io.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.*;
import java.util.concurrent.*;
import java.util.zip.*;

/**
 * Process-wide bridge connecting the clean-room Android framework shim to Zydra's
 * host runtime (APK zip archive, rootfs directories, device identity, GPS, Logcat,
 * and shared-memory/PNG frame output).
 */
public final class ZydraRuntimeBridge {
    private static volatile ZydraRuntimeBridge INSTANCE;

    public final String instanceId;
    public final String packageName;
    public final String mainActivity;
    public final String applicationClass;
    public final File apkFile;
    public final File rootfsDir;
    public final File dataDir;
    public final File filesDir;
    public final File cacheDir;
    public final File codeCacheDir;
    public volatile int screenWidth;
    public volatile int screenHeight;
    public final int densityDpi;
    public final String model;
    public final String manufacturer;
    public final String brand;
    public final String device;
    public final String fingerprint;
    public final String androidId;
    public final String serial;

    public volatile double gpsLat = 37.7749;
    public volatile double gpsLon = -122.4194;
    public volatile double gpsAlt = 15.0;
    public volatile float batteryLevel = 85.0f;
    public volatile int orientationDeg = 0;

    private final ZipFile apkZip;
    private final Map<String, byte[]> entryCache = new ConcurrentHashMap<>();
    private final List<String> apkEntries;
    private final ZydraResourceTable resourceTable;
    private final PrintStream ipcOut;
    private final Object ipcLock = new Object();
    private volatile boolean frameDirty = true;

    public ZydraRuntimeBridge(
            String instanceId,
            String packageName,
            String mainActivity,
            String applicationClass,
            File apkFile,
            File rootfsDir,
            int screenWidth,
            int screenHeight,
            int densityDpi,
            String model,
            String manufacturer,
            String brand,
            String device,
            String fingerprint,
            String androidId,
            String serial,
            PrintStream ipcOut) throws IOException {
        this.instanceId = instanceId;
        this.packageName = packageName;
        this.mainActivity = mainActivity;
        this.applicationClass = applicationClass;
        this.apkFile = apkFile;
        this.rootfsDir = rootfsDir;
        this.dataDir = new File(rootfsDir, "data/user/0/" + packageName);
        this.filesDir = new File(dataDir, "files");
        this.cacheDir = new File(dataDir, "cache");
        this.codeCacheDir = new File(dataDir, "code_cache");
        this.filesDir.mkdirs();
        this.cacheDir.mkdirs();
        this.codeCacheDir.mkdirs();
        new File(dataDir, "shared_prefs").mkdirs();
        new File(dataDir, "databases").mkdirs();

        this.screenWidth = Math.max(1, screenWidth);
        this.screenHeight = Math.max(1, screenHeight);
        this.densityDpi = Math.max(120, densityDpi);
        this.model = model != null ? model : "Pixel 8";
        this.manufacturer = manufacturer != null ? manufacturer : "Google";
        this.brand = brand != null ? brand : "google";
        this.device = device != null ? device : "shiba";
        this.fingerprint = fingerprint != null
                ? fingerprint
                : "google/shiba/shiba:14/AP2A.240905.003/12231197:user/release-keys";
        this.androidId = androidId != null ? androidId : "0123456789abcdef";
        this.serial = serial != null ? serial : "ZYDRA0001";
        this.ipcOut = ipcOut;

        this.apkZip = (apkFile != null && apkFile.isFile()) ? new ZipFile(apkFile) : null;
        List<String> names = new ArrayList<>();
        if (this.apkZip != null) {
            Enumeration<? extends ZipEntry> en = this.apkZip.entries();
            while (en.hasMoreElements()) {
                names.add(en.nextElement().getName());
            }
        }
        this.apkEntries = Collections.unmodifiableList(names);

        byte[] arsc = readApkEntry("resources.arsc");
        this.resourceTable = arsc != null ? ZydraResourceTable.parse(arsc) : ZydraResourceTable.empty();
        INSTANCE = this;
    }

    public static ZydraRuntimeBridge get() {
        return INSTANCE;
    }

    public ZydraResourceTable resources() {
        return resourceTable;
    }

    public List<String> listApkEntries() {
        return apkEntries;
    }

    public List<String> listAssets(String path) {
        String prefix = path == null || path.isEmpty() ? "assets/" : "assets/" + path.replaceAll("^/+|/+$", "") + "/";
        Set<String> children = new LinkedHashSet<>();
        for (String name : apkEntries) {
            if (name.startsWith(prefix)) {
                String rest = name.substring(prefix.length());
                if (rest.isEmpty()) continue;
                int slash = rest.indexOf('/');
                children.add(slash >= 0 ? rest.substring(0, slash) : rest);
            }
        }
        return new ArrayList<>(children);
    }

    public byte[] readApkEntry(String path) {
        if (path == null || apkZip == null) return null;
        String clean = path.startsWith("/") ? path.substring(1) : path;
        byte[] cached = entryCache.get(clean);
        if (cached != null) return cached;
        ZipEntry entry = apkZip.getEntry(clean);
        if (entry == null) return null;
        try (InputStream in = apkZip.getInputStream(entry)) {
            byte[] bytes = in.readAllBytes();
            if (bytes.length <= 2 * 1024 * 1024) {
                entryCache.put(clean, bytes);
            }
            return bytes;
        } catch (IOException e) {
            return null;
        }
    }

    public void markDirty() {
        frameDirty = true;
    }

    public boolean consumeDirty() {
        boolean d = frameDirty;
        frameDirty = false;
        return d;
    }

    public void emitLog(String level, String tag, String msg) {
        if (ipcOut == null) return;
        String json = "{\"event\":\"log\",\"level\":\"" + esc(level)
                + "\",\"tag\":\"" + esc(tag)
                + "\",\"message\":\"" + esc(msg) + "\"}";
        synchronized (ipcLock) {
            ipcOut.println(json);
            ipcOut.flush();
        }
    }

    public void emitEventJson(String jsonLine) {
        if (ipcOut == null) return;
        synchronized (ipcLock) {
            ipcOut.println(jsonLine);
            ipcOut.flush();
        }
    }

    public static String esc(String s) {
        if (s == null) return "";
        StringBuilder sb = new StringBuilder(s.length() + 8);
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            switch (c) {
                case '"' -> sb.append("\\\"");
                case '\\' -> sb.append("\\\\");
                case '\n' -> sb.append("\\n");
                case '\r' -> sb.append("\\r");
                case '\t' -> sb.append("\\t");
                default -> {
                    if (c < 0x20) {
                        sb.append(String.format("\\u%04x", (int) c));
                    } else {
                        sb.append(c);
                    }
                }
            }
        }
        return sb.toString();
    }
}

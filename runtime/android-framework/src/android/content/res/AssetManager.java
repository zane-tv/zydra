// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.content.res;

import com.zydra.runtime.ZydraRuntimeBridge;
import java.io.*;
import java.util.*;

public final class AssetManager implements AutoCloseable {
    public static final int ACCESS_UNKNOWN = 0;
    public static final int ACCESS_RANDOM = 1;
    public static final int ACCESS_STREAMING = 2;
    public static final int ACCESS_BUFFER = 3;

    public InputStream open(String fileName) throws IOException {
        return open(fileName, ACCESS_STREAMING);
    }

    public InputStream open(String fileName, int accessMode) throws IOException {
        ZydraRuntimeBridge b = ZydraRuntimeBridge.get();
        if (b != null && fileName != null) {
            String clean = fileName.startsWith("/") ? fileName.substring(1) : fileName;
            byte[] data = b.readApkEntry("assets/" + clean);
            if (data == null) data = b.readApkEntry(clean);
            if (data != null) return new ByteArrayInputStream(data);
        }
        throw new FileNotFoundException("Asset not found: " + fileName);
    }

    public String[] list(String path) throws IOException {
        ZydraRuntimeBridge b = ZydraRuntimeBridge.get();
        if (b == null) return new String[0];
        List<String> items = b.listAssets(path);
        return items.toArray(new String[0]);
    }

    public String[] getLocales() {
        return new String[] { "en-US", "vi-VN" };
    }

    @Override
    public void close() {}
}

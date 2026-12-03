// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package com.zydra.runtime;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.*;

/**
 * Clean-room parser for Android {@code resources.arsc} binary resource tables.
 * Resolves {@code @string}, {@code @color}, {@code @dimen}, {@code @bool}, {@code @integer},
 * and file paths ({@code @drawable}, {@code @layout}, {@code @mipmap}, {@code @font}).
 */
public final class ZydraResourceTable {
    public static final class Entry {
        public final int resId;
        public final String typeName;
        public final String name;
        public final int dataType;
        public final int data;
        public final String stringValue;

        public Entry(int resId, String typeName, String name, int dataType, int data, String stringValue) {
            this.resId = resId;
            this.typeName = typeName;
            this.name = name;
            this.dataType = dataType;
            this.data = data;
            this.stringValue = stringValue;
        }
    }

    private final Map<Integer, Entry> byId = new HashMap<>();
    private final Map<String, Entry> byTypeAndName = new HashMap<>();

    private ZydraResourceTable() {}

    public static ZydraResourceTable empty() {
        return new ZydraResourceTable();
    }

    public Entry get(int resId) {
        return byId.get(resId);
    }

    public int getIdentifier(String name, String defType, String defPackage) {
        if (name == null) return 0;
        String cleanName = name;
        String type = defType;
        int colon = cleanName.indexOf(':');
        if (colon >= 0) cleanName = cleanName.substring(colon + 1);
        int slash = cleanName.indexOf('/');
        if (slash >= 0) {
            type = cleanName.substring(0, slash);
            cleanName = cleanName.substring(slash + 1);
        }
        if (type != null) {
            Entry e = byTypeAndName.get(type + "/" + cleanName);
            if (e != null) return e.resId;
        }
        for (Entry e : byId.values()) {
            if (e.name.equals(cleanName) && (type == null || e.typeName.equals(type))) {
                return e.resId;
            }
        }
        return 0;
    }

    public String getString(int resId) {
        Entry e = resolveRef(resId, 6);
        if (e == null) return null;
        if (e.stringValue != null) return e.stringValue;
        return null;
    }

    public Integer getColor(int resId) {
        Entry e = resolveRef(resId, 6);
        if (e == null) return null;
        if (e.dataType >= 0x1c && e.dataType <= 0x1f) {
            return e.data;
        }
        return null;
    }

    public Entry resolveRef(int resId, int depth) {
        Entry e = byId.get(resId);
        if (e == null || depth <= 0) return e;
        if (e.dataType == 0x01 && e.data != 0 && e.data != resId) {
            Entry next = resolveRef(e.data, depth - 1);
            if (next != null) return next;
        }
        return e;
    }

    public static ZydraResourceTable parse(byte[] raw) {
        ZydraResourceTable table = new ZydraResourceTable();
        if (raw == null || raw.length < 12) return table;
        try {
            ByteBuffer buf = ByteBuffer.wrap(raw).order(ByteOrder.LITTLE_ENDIAN);
            int type = buf.getShort(0) & 0xFFFF;
            int headerSize = buf.getShort(2) & 0xFFFF;
            int chunkSize = buf.getInt(4);
            if (type != 0x0002 || chunkSize > raw.length) return table;

            List<String> globalStrings = Collections.emptyList();
            int pos = headerSize;
            while (pos + 8 <= chunkSize) {
                int cType = buf.getShort(pos) & 0xFFFF;
                int cHeader = buf.getShort(pos + 2) & 0xFFFF;
                int cSize = buf.getInt(pos + 4);
                if (cSize < 8 || pos + cSize > raw.length) break;
                if (cType == 0x0001) {
                    globalStrings = parseStringPool(raw, pos, cSize);
                } else if (cType == 0x0200) {
                    parsePackage(raw, pos, cHeader, cSize, globalStrings, table);
                }
                pos += cSize;
            }
        } catch (Throwable ignored) {}
        return table;
    }

    private static void parsePackage(
            byte[] raw, int base, int headerSize, int chunkSize,
            List<String> globalStrings, ZydraResourceTable out) {
        ByteBuffer buf = ByteBuffer.wrap(raw).order(ByteOrder.LITTLE_ENDIAN);
        int pkgId = buf.getInt(base + 8);
        int typeStringsOff = buf.getInt(base + 268);
        int keyStringsOff = buf.getInt(base + 276);
        List<String> typeStrings = typeStringsOff > 0 && base + typeStringsOff + 8 <= base + chunkSize
                ? parseStringPool(raw, base + typeStringsOff, buf.getInt(base + typeStringsOff + 4))
                : Collections.emptyList();
        List<String> keyStrings = keyStringsOff > 0 && base + keyStringsOff + 8 <= base + chunkSize
                ? parseStringPool(raw, base + keyStringsOff, buf.getInt(base + keyStringsOff + 4))
                : Collections.emptyList();

        int pos = base + headerSize;
        int end = base + chunkSize;
        while (pos + 8 <= end) {
            int cType = buf.getShort(pos) & 0xFFFF;
            int cHeader = buf.getShort(pos + 2) & 0xFFFF;
            int cSize = buf.getInt(pos + 4);
            if (cSize < 8 || pos + cSize > end) break;
            if (cType == 0x0201) {
                parseTypeChunk(raw, pos, cHeader, cSize, pkgId, typeStrings, keyStrings, globalStrings, out);
            }
            pos += cSize;
        }
    }

    private static void parseTypeChunk(
            byte[] raw, int base, int headerSize, int chunkSize, int pkgId,
            List<String> typeStrings, List<String> keyStrings, List<String> globalStrings,
            ZydraResourceTable out) {
        ByteBuffer buf = ByteBuffer.wrap(raw).order(ByteOrder.LITTLE_ENDIAN);
        int typeId = buf.get(base + 8) & 0xFF;
        int flags = buf.get(base + 9) & 0xFF;
        int entryCount = buf.getInt(base + 12);
        int entriesStart = buf.getInt(base + 16);
        boolean isSparse = (flags & 0x01) != 0;
        boolean isOffset16 = (flags & 0x02) != 0;
        String typeName = (typeId >= 1 && typeId <= typeStrings.size()) ? typeStrings.get(typeId - 1) : ("type" + typeId);

        int offsetsBase = base + headerSize;
        int dataBase = base + entriesStart;
        int end = base + chunkSize;

        for (int i = 0; i < entryCount; i++) {
            int entryIndex;
            int relOffset;
            if (isSparse) {
                int offPos = offsetsBase + i * 4;
                if (offPos + 4 > end) break;
                entryIndex = buf.getShort(offPos) & 0xFFFF;
                relOffset = (buf.getShort(offPos + 2) & 0xFFFF) * 4;
            } else if (isOffset16) {
                int offPos = offsetsBase + i * 2;
                if (offPos + 2 > end) break;
                int rawOff = buf.getShort(offPos) & 0xFFFF;
                if (rawOff == 0xFFFF) continue;
                entryIndex = i;
                relOffset = rawOff * 4;
            } else {
                int offPos = offsetsBase + i * 4;
                if (offPos + 4 > end) break;
                int rawOff = buf.getInt(offPos);
                if (rawOff == -1) continue;
                entryIndex = i;
                relOffset = rawOff;
            }

            int ePos = dataBase + relOffset;
            if (ePos + 8 > end) continue;
            int eSize = buf.getShort(ePos) & 0xFFFF;
            int eFlags = buf.getShort(ePos + 2) & 0xFFFF;
            int keyIdx = buf.getInt(ePos + 4);
            boolean isComplex = (eFlags & 0x01) != 0;
            boolean isCompact = (eFlags & 0x08) != 0;

            int resId = (pkgId << 24) | (typeId << 16) | (entryIndex & 0xFFFF);
            String keyName = (keyIdx >= 0 && keyIdx < keyStrings.size()) ? keyStrings.get(keyIdx) : ("res_" + entryIndex);

            int valType;
            int valData;
            if (isCompact) {
                valType = (eFlags >> 8) & 0xFF;
                valData = keyIdx;
                keyName = (eSize >= 0 && eSize < keyStrings.size()) ? keyStrings.get(eSize) : ("res_" + entryIndex);
            } else if (isComplex) {
                continue;
            } else {
                int vPos = ePos + Math.max(8, eSize);
                if (vPos + 8 > end) continue;
                valType = buf.get(vPos + 3) & 0xFF;
                valData = buf.getInt(vPos + 4);
            }

            String strVal = null;
            if (valType == 0x03 && valData >= 0 && valData < globalStrings.size()) {
                strVal = globalStrings.get(valData);
            }
            Entry entry = new Entry(resId, typeName, keyName, valType, valData, strVal);
            // Prefer first non-empty default config or keep existing if already populated with string
            if (!out.byId.containsKey(resId) || (out.byId.get(resId).stringValue == null && strVal != null)) {
                out.byId.put(resId, entry);
                out.byTypeAndName.put(typeName + "/" + keyName, entry);
            }
        }
    }

    public static List<String> parseStringPool(byte[] raw, int base, int chunkSize) {
        if (base + 28 > raw.length) return Collections.emptyList();
        ByteBuffer buf = ByteBuffer.wrap(raw).order(ByteOrder.LITTLE_ENDIAN);
        int stringCount = buf.getInt(base + 8);
        int flags = buf.getInt(base + 16);
        int stringsStart = buf.getInt(base + 20);
        boolean isUtf8 = (flags & 0x100) != 0;

        int offsetsBase = base + 28;
        int dataBase = base + stringsStart;
        int limit = Math.min(raw.length, base + chunkSize);
        List<String> result = new ArrayList<>(Math.max(0, Math.min(stringCount, 200_000)));

        for (int i = 0; i < stringCount; i++) {
            int oPos = offsetsBase + i * 4;
            if (oPos + 4 > limit) break;
            int sOff = buf.getInt(oPos);
            int p = dataBase + sOff;
            if (p < 0 || p >= limit) {
                result.add("");
                continue;
            }
            if (isUtf8) {
                int b0 = raw[p++] & 0xFF;
                if ((b0 & 0x80) != 0 && p < limit) p++;
                if (p >= limit) { result.add(""); continue; }
                int len = raw[p++] & 0xFF;
                if ((len & 0x80) != 0 && p < limit) {
                    len = ((len & 0x7F) << 8) | (raw[p++] & 0xFF);
                }
                int end = Math.min(limit, p + len);
                result.add(new String(raw, p, Math.max(0, end - p), StandardCharsets.UTF_8));
            } else {
                if (p + 2 > limit) { result.add(""); continue; }
                int len = buf.getShort(p) & 0xFFFF;
                p += 2;
                if ((len & 0x8000) != 0 && p + 2 <= limit) {
                    len = ((len & 0x7FFF) << 16) | (buf.getShort(p) & 0xFFFF);
                    p += 2;
                }
                int byteLen = Math.min(limit - p, len * 2);
                result.add(new String(raw, p, Math.max(0, byteLen), StandardCharsets.UTF_16LE));
            }
        }
        return result;
    }
}

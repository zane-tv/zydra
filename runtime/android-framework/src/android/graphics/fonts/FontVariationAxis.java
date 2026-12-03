// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics.fonts;

import java.util.*;

public final class FontVariationAxis {
    private final String tag;
    private final float styleValue;

    public FontVariationAxis(String tagString, float styleValue) {
        if (tagString == null || tagString.length() != 4) {
            throw new IllegalArgumentException("Illegal tag: " + tagString);
        }
        this.tag = tagString;
        this.styleValue = styleValue;
    }

    public String getTag() { return tag; }
    public float getStyleValue() { return styleValue; }

    public int getOpenTypeTagValue() {
        return (tag.charAt(0) << 24) | (tag.charAt(1) << 16) | (tag.charAt(2) << 8) | tag.charAt(3);
    }

    @Override
    public String toString() {
        return "'" + tag + "' " + styleValue;
    }

    public static String toFontVariationSettings(FontVariationAxis[] axes) {
        if (axes == null || axes.length == 0) return "";
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < axes.length; i++) {
            if (axes[i] == null) continue;
            if (sb.length() > 0) sb.append(',');
            sb.append(axes[i].toString());
        }
        return sb.toString();
    }

    public static FontVariationAxis[] fromFontVariationSettings(String settings) {
        if (settings == null || settings.trim().isEmpty()) return null;
        String[] parts = settings.split(",");
        List<FontVariationAxis> list = new ArrayList<>();
        for (String p : parts) {
            String t = p.trim();
            if (t.isEmpty()) continue;
            String[] kv = t.split("\\s+");
            if (kv.length >= 2) {
                String tag = kv[0].replace("'", "").replace("\"", "");
                if (tag.length() == 4) {
                    try {
                        list.add(new FontVariationAxis(tag, Float.parseFloat(kv[1])));
                    } catch (NumberFormatException ignored) {}
                }
            }
        }
        return list.isEmpty() ? null : list.toArray(new FontVariationAxis[0]);
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) return true;
        if (!(o instanceof FontVariationAxis other)) return false;
        return Float.compare(other.styleValue, styleValue) == 0 && Objects.equals(tag, other.tag);
    }

    @Override
    public int hashCode() {
        return Objects.hash(tag, styleValue);
    }
}

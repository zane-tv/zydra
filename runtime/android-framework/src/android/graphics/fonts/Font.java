// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics.fonts;

import android.content.res.AssetManager;
import android.content.res.Resources;
import android.os.ParcelFileDescriptor;
import java.io.*;
import java.nio.ByteBuffer;

public final class Font {
    final java.awt.Font awtFont;
    private final FontStyle style;
    private final FontVariationAxis[] axes;
    private final int ttcIndex;

    Font(java.awt.Font awtFont, FontStyle style, FontVariationAxis[] axes, int ttcIndex) {
        this.awtFont = awtFont;
        this.style = style != null ? style : new FontStyle();
        this.axes = axes;
        this.ttcIndex = ttcIndex;
    }

    public java.awt.Font getAwtFont() { return awtFont; }
    public FontStyle getStyle() { return style; }
    public FontVariationAxis[] getAxes() { return axes; }
    public int getTtcIndex() { return ttcIndex; }

    public static final class Builder {
        private java.awt.Font loaded;
        private int weight = FontStyle.FONT_WEIGHT_NORMAL;
        private int slant = FontStyle.FONT_SLANT_UPRIGHT;
        private int ttcIndex = 0;
        private FontVariationAxis[] axes;

        public Builder(ByteBuffer buffer) {
            if (buffer != null) {
                try {
                    ByteBuffer dup = buffer.duplicate();
                    byte[] bytes = new byte[dup.remaining()];
                    dup.get(bytes);
                    loaded = java.awt.Font.createFont(java.awt.Font.TRUETYPE_FONT, new ByteArrayInputStream(bytes));
                } catch (Throwable ignored) {}
            }
        }

        public Builder(File path) {
            if (path != null && path.isFile()) {
                try { loaded = java.awt.Font.createFont(java.awt.Font.TRUETYPE_FONT, path); } catch (Throwable ignored) {}
            }
        }

        public Builder(ParcelFileDescriptor fd) {
            if (fd != null) {
                try (FileInputStream in = new FileInputStream(fd.getFileDescriptor())) {
                    loaded = java.awt.Font.createFont(java.awt.Font.TRUETYPE_FONT, in);
                } catch (Throwable ignored) {}
            }
        }

        public Builder(AssetManager am, String path) {
            if (am != null && path != null) {
                try (InputStream in = am.open(path)) {
                    loaded = java.awt.Font.createFont(java.awt.Font.TRUETYPE_FONT, in);
                } catch (Throwable ignored) {}
            }
        }

        public Builder(Resources res, int resId) {
            if (res != null) {
                try (InputStream in = res.openRawResource(resId)) {
                    loaded = java.awt.Font.createFont(java.awt.Font.TRUETYPE_FONT, in);
                } catch (Throwable ignored) {}
            }
        }

        public Builder(Font font) {
            if (font != null) {
                this.loaded = font.awtFont;
                this.weight = font.style.getWeight();
                this.slant = font.style.getSlant();
                this.ttcIndex = font.ttcIndex;
                this.axes = font.axes;
            }
        }

        public Builder setWeight(int weight) { this.weight = weight; return this; }
        public Builder setSlant(int slant) { this.slant = slant; return this; }
        public Builder setTtcIndex(int ttcIndex) { this.ttcIndex = ttcIndex; return this; }
        public Builder setFontVariationSettings(String variationSettings) {
            this.axes = FontVariationAxis.fromFontVariationSettings(variationSettings);
            return this;
        }
        public Builder setFontVariationSettings(FontVariationAxis[] axes) {
            this.axes = axes;
            return this;
        }

        public Font build() throws IOException {
            java.awt.Font f = loaded != null ? loaded : new java.awt.Font(java.awt.Font.SANS_SERIF, java.awt.Font.PLAIN, 14);
            return new Font(f, new FontStyle(weight, slant), axes, ttcIndex);
        }
    }
}

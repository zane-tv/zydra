// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics;

import android.content.res.AssetManager;
import android.graphics.fonts.FontFamily;
import android.graphics.fonts.FontStyle;
import android.graphics.fonts.FontVariationAxis;
import java.awt.Font;
import java.io.*;

public class Typeface {
    public static final int NORMAL = 0;
    public static final int BOLD = 1;
    public static final int ITALIC = 2;
    public static final int BOLD_ITALIC = 3;

    public static final Typeface DEFAULT = new Typeface(new Font(Font.SANS_SERIF, Font.PLAIN, 14), NORMAL, 400);
    public static final Typeface DEFAULT_BOLD = new Typeface(new Font(Font.SANS_SERIF, Font.BOLD, 14), BOLD, 700);
    public static final Typeface SANS_SERIF = DEFAULT;
    public static final Typeface SERIF = new Typeface(new Font(Font.SERIF, Font.PLAIN, 14), NORMAL, 400);
    public static final Typeface MONOSPACE = new Typeface(new Font(Font.MONOSPACED, Font.PLAIN, 14), NORMAL, 400);

    private final Font awtFont;
    private final int style;
    private final int weight;

    private Typeface(Font font, int style, int weight) {
        this.awtFont = font != null ? font : DEFAULT.awtFont;
        this.style = style;
        this.weight = weight;
    }

    public Font toAwtFont(float sizePx) {
        return awtFont.deriveFont(Math.max(1f, sizePx));
    }

    public int getStyle() { return style; }
    public int getWeight() { return weight; }
    public boolean isBold() { return (style & BOLD) != 0 || weight >= 600; }
    public boolean isItalic() { return (style & ITALIC) != 0; }

    public static Typeface create(String familyName, int style) {
        String name = Font.SANS_SERIF;
        if (familyName != null) {
            String low = familyName.toLowerCase(java.util.Locale.ROOT);
            if (low.contains("mono")) name = Font.MONOSPACED;
            else if (low.contains("serif") && !low.contains("sans")) name = Font.SERIF;
        }
        int awtStyle = ((style & BOLD) != 0 ? Font.BOLD : 0) | ((style & ITALIC) != 0 ? Font.ITALIC : 0);
        return new Typeface(new Font(name, awtStyle, 14), style, (style & BOLD) != 0 ? 700 : 400);
    }

    public static Typeface create(Typeface family, int style) {
        Typeface base = family != null ? family : DEFAULT;
        int awtStyle = ((style & BOLD) != 0 ? Font.BOLD : 0) | ((style & ITALIC) != 0 ? Font.ITALIC : 0);
        return new Typeface(base.awtFont.deriveFont(awtStyle), style, (style & BOLD) != 0 ? 700 : 400);
    }

    public static Typeface create(Typeface family, int weight, boolean italic) {
        int st = (weight >= 600 ? BOLD : 0) | (italic ? ITALIC : 0);
        Typeface base = family != null ? family : DEFAULT;
        int awtStyle = (weight >= 600 ? Font.BOLD : 0) | (italic ? Font.ITALIC : 0);
        return new Typeface(base.awtFont.deriveFont(awtStyle), st, weight);
    }

    public static Typeface defaultFromStyle(int style) {
        return create(DEFAULT, style);
    }

    public static Typeface createFromAsset(AssetManager mgr, String path) {
        if (mgr != null && path != null) {
            try (InputStream in = mgr.open(path)) {
                Font f = Font.createFont(Font.TRUETYPE_FONT, in);
                return new Typeface(f, NORMAL, 400);
            } catch (Throwable ignored) {}
        }
        return DEFAULT;
    }

    public static Typeface createFromFile(File file) {
        if (file != null && file.isFile()) {
            try {
                Font f = Font.createFont(Font.TRUETYPE_FONT, file);
                return new Typeface(f, NORMAL, 400);
            } catch (Throwable ignored) {}
        }
        return DEFAULT;
    }

    public static Typeface createFromFile(String path) {
        return path != null ? createFromFile(new File(path)) : DEFAULT;
    }

    public static final class Builder {
        private Font loadedFont;
        private int weight = 400;
        private int italic = 0;

        public Builder(File path) {
            if (path != null && path.isFile()) {
                try { loadedFont = Font.createFont(Font.TRUETYPE_FONT, path); } catch (Throwable ignored) {}
            }
        }
        public Builder(FileDescriptor fd) {
            if (fd != null) {
                try (FileInputStream in = new FileInputStream(fd)) {
                    loadedFont = Font.createFont(Font.TRUETYPE_FONT, in);
                } catch (Throwable ignored) {}
            }
        }
        public Builder(String path) { this(path != null ? new File(path) : (File) null); }
        public Builder(AssetManager assetManager, String path) {
            if (assetManager != null && path != null) {
                try (InputStream in = assetManager.open(path)) {
                    loadedFont = Font.createFont(Font.TRUETYPE_FONT, in);
                } catch (Throwable ignored) {}
            }
        }

        public Builder setWeight(int weight) { this.weight = weight; return this; }
        public Builder setItalic(boolean italic) { this.italic = italic ? 1 : 0; return this; }
        public Builder setTtcIndex(int ttcIndex) { return this; }
        public Builder setFontVariationSettings(String variationSettings) { return this; }
        public Builder setFontVariationSettings(FontVariationAxis[] axes) { return this; }
        public Builder setFallback(String familyName) { return this; }

        public Typeface build() {
            int st = (weight >= 600 ? BOLD : 0) | (italic != 0 ? ITALIC : 0);
            if (loadedFont != null) {
                Font f = loadedFont;
                if (italic != 0) f = f.deriveFont(Font.ITALIC);
                return new Typeface(f, st, weight);
            }
            return create(DEFAULT, weight, italic != 0);
        }
    }

    public static final class CustomFallbackBuilder {
        private Font loadedFont;
        private int weight = 400;
        private boolean italic = false;

        public CustomFallbackBuilder(FontFamily family) {
            if (family != null && family.getSize() > 0) {
                android.graphics.fonts.Font f = family.getFont(0);
                if (f != null) {
                    this.loadedFont = f.getAwtFont();
                    if (f.getStyle() != null) {
                        this.weight = f.getStyle().getWeight();
                        this.italic = f.getStyle().getSlant() == FontStyle.FONT_SLANT_ITALIC;
                    }
                }
            }
        }
        public CustomFallbackBuilder addCustomFallback(FontFamily family) {
            if (loadedFont == null && family != null && family.getSize() > 0) {
                this.loadedFont = family.getFont(0).getAwtFont();
            }
            return this;
        }
        public CustomFallbackBuilder setSystemFallback(String familyName) { return this; }
        public CustomFallbackBuilder setStyle(FontStyle style) {
            if (style != null) {
                this.weight = style.getWeight();
                this.italic = style.getSlant() == FontStyle.FONT_SLANT_ITALIC;
            }
            return this;
        }
        public Typeface build() {
            int st = (weight >= 600 ? BOLD : 0) | (italic ? ITALIC : 0);
            if (loadedFont != null) {
                Font f = italic ? loadedFont.deriveFont(Font.ITALIC) : loadedFont;
                return new Typeface(f, st, weight);
            }
            return create(DEFAULT, weight, italic);
        }
    }
}

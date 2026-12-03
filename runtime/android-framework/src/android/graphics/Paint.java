// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics;

import java.awt.BasicStroke;
import java.awt.Font;
import java.awt.FontMetrics;
import java.awt.Graphics2D;
import java.awt.image.BufferedImage;

public class Paint {
    public static final int ANTI_ALIAS_FLAG = 0x01;
    public static final int FILTER_BITMAP_FLAG = 0x02;
    public static final int DITHER_FLAG = 0x04;
    public static final int UNDERLINE_TEXT_FLAG = 0x08;
    public static final int STRIKE_THRU_TEXT_FLAG = 0x10;
    public static final int FAKE_BOLD_TEXT_FLAG = 0x20;
    public static final int LINEAR_TEXT_FLAG = 0x40;
    public static final int SUBPIXEL_TEXT_FLAG = 0x80;

    public enum Style { FILL, STROKE, FILL_AND_STROKE }
    public enum Cap { BUTT, ROUND, SQUARE }
    public enum Join { MITER, ROUND, BEVEL }
    public enum Align { LEFT, CENTER, RIGHT }

    public static class FontMetrics {
        public float top;
        public float ascent;
        public float descent;
        public float bottom;
        public float leading;
    }

    public static class FontMetricsInt {
        public int top;
        public int ascent;
        public int descent;
        public int bottom;
        public int leading;
    }

    private static final Graphics2D METRICS_G2D;
    static {
        BufferedImage img = new BufferedImage(1, 1, BufferedImage.TYPE_INT_ARGB);
        METRICS_G2D = img.createGraphics();
    }

    private int flags;
    private int color = Color.BLACK;
    private Style style = Style.FILL;
    private Cap strokeCap = Cap.BUTT;
    private Join strokeJoin = Join.MITER;
    private float strokeWidth = 1f;
    private float strokeMiter = 4f;
    private Align textAlign = Align.LEFT;
    private float textSize = 36f;
    private float textScaleX = 1f;
    private float textSkewX = 0f;
    private float letterSpacing = 0f;
    private Typeface typeface = Typeface.DEFAULT;
    private Shader shader;
    private ColorFilter colorFilter;
    private Xfermode xfermode;
    private PathEffect pathEffect;
    private BlendMode blendMode;

    public Paint() { this(0); }
    public Paint(int flags) { this.flags = flags; }
    public Paint(Paint paint) { set(paint); }

    public void set(Paint src) {
        if (src == null) return;
        this.flags = src.flags;
        this.color = src.color;
        this.style = src.style;
        this.strokeCap = src.strokeCap;
        this.strokeJoin = src.strokeJoin;
        this.strokeWidth = src.strokeWidth;
        this.strokeMiter = src.strokeMiter;
        this.textAlign = src.textAlign;
        this.textSize = src.textSize;
        this.textScaleX = src.textScaleX;
        this.textSkewX = src.textSkewX;
        this.letterSpacing = src.letterSpacing;
        this.typeface = src.typeface;
        this.shader = src.shader;
        this.colorFilter = src.colorFilter;
        this.xfermode = src.xfermode;
        this.pathEffect = src.pathEffect;
        this.blendMode = src.blendMode;
    }

    public void reset() {
        flags = 0; color = Color.BLACK; style = Style.FILL;
        strokeCap = Cap.BUTT; strokeJoin = Join.MITER; strokeWidth = 1f; strokeMiter = 4f;
        textAlign = Align.LEFT; textSize = 36f; textScaleX = 1f; textSkewX = 0f; letterSpacing = 0f;
        typeface = Typeface.DEFAULT; shader = null; colorFilter = null; xfermode = null; pathEffect = null; blendMode = null;
    }

    public int getFlags() { return flags; }
    public void setFlags(int flags) { this.flags = flags; }
    public boolean isAntiAlias() { return (flags & ANTI_ALIAS_FLAG) != 0; }
    public void setAntiAlias(boolean aa) { flags = aa ? (flags | ANTI_ALIAS_FLAG) : (flags & ~ANTI_ALIAS_FLAG); }
    public boolean isFilterBitmap() { return (flags & FILTER_BITMAP_FLAG) != 0; }
    public void setFilterBitmap(boolean filter) { flags = filter ? (flags | FILTER_BITMAP_FLAG) : (flags & ~FILTER_BITMAP_FLAG); }
    public boolean isDither() { return (flags & DITHER_FLAG) != 0; }
    public void setDither(boolean dither) { flags = dither ? (flags | DITHER_FLAG) : (flags & ~DITHER_FLAG); }
    public boolean isSubpixelText() { return (flags & SUBPIXEL_TEXT_FLAG) != 0; }
    public void setSubpixelText(boolean subpixel) { flags = subpixel ? (flags | SUBPIXEL_TEXT_FLAG) : (flags & ~SUBPIXEL_TEXT_FLAG); }
    public boolean isLinearText() { return (flags & LINEAR_TEXT_FLAG) != 0; }
    public void setLinearText(boolean linear) { flags = linear ? (flags | LINEAR_TEXT_FLAG) : (flags & ~LINEAR_TEXT_FLAG); }
    public int getHinting() { return 0; }
    public void setHinting(int mode) {}
    public void setElegantTextHeight(boolean elegant) {}
    public boolean isUnderlineText() { return (flags & UNDERLINE_TEXT_FLAG) != 0; }
    public void setUnderlineText(boolean underline) { flags = underline ? (flags | UNDERLINE_TEXT_FLAG) : (flags & ~UNDERLINE_TEXT_FLAG); }
    public boolean isStrikeThruText() { return (flags & STRIKE_THRU_TEXT_FLAG) != 0; }
    public void setStrikeThruText(boolean strike) { flags = strike ? (flags | STRIKE_THRU_TEXT_FLAG) : (flags & ~STRIKE_THRU_TEXT_FLAG); }
    public void setFakeBoldText(boolean bold) { flags = bold ? (flags | FAKE_BOLD_TEXT_FLAG) : (flags & ~FAKE_BOLD_TEXT_FLAG); }
    public boolean isFakeBoldText() { return (flags & FAKE_BOLD_TEXT_FLAG) != 0; }
    public long getColorLong() { return ((long) color) << 32; }

    public Style getStyle() { return style; }
    public void setStyle(Style style) { this.style = style != null ? style : Style.FILL; }

    public int getColor() { return color; }
    public void setColor(int color) { this.color = color; }
    public void setColor(long colorLong) {
        // Android ColorLong packs sRGB ARGB in high 32 bits when low 6 bits == 0
        if ((colorLong & 0x3FL) == 0L) {
            this.color = (int) (colorLong >>> 32);
        } else {
            this.color = (int) (colorLong >>> 32);
        }
    }
    public int getAlpha() { return Color.alpha(color); }
    public void setAlpha(int a) { this.color = (this.color & 0x00FFFFFF) | ((a & 0xFF) << 24); }
    public void setARGB(int a, int r, int g, int b) { this.color = Color.argb(a, r, g, b); }

    public float getStrokeWidth() { return strokeWidth; }
    public void setStrokeWidth(float width) { this.strokeWidth = Math.max(0f, width); }
    public float getStrokeMiter() { return strokeMiter; }
    public void setStrokeMiter(float miter) { this.strokeMiter = Math.max(1f, miter); }
    public Cap getStrokeCap() { return strokeCap; }
    public void setStrokeCap(Cap cap) { this.strokeCap = cap != null ? cap : Cap.BUTT; }
    public Join getStrokeJoin() { return strokeJoin; }
    public void setStrokeJoin(Join join) { this.strokeJoin = join != null ? join : Join.MITER; }

    public Shader getShader() { return shader; }
    public Shader setShader(Shader shader) { this.shader = shader; return shader; }
    public ColorFilter getColorFilter() { return colorFilter; }
    public ColorFilter setColorFilter(ColorFilter filter) { this.colorFilter = filter; return filter; }
    public Xfermode getXfermode() { return xfermode; }
    public Xfermode setXfermode(Xfermode xfermode) { this.xfermode = xfermode; return xfermode; }
    public BlendMode getBlendMode() { return blendMode; }
    public void setBlendMode(BlendMode mode) { this.blendMode = mode; }
    public PathEffect getPathEffect() { return pathEffect; }
    public PathEffect setPathEffect(PathEffect effect) { this.pathEffect = effect; return effect; }
    public MaskFilter setMaskFilter(MaskFilter maskfilter) { return maskfilter; }
    public void setShadowLayer(float radius, float dx, float dy, int shadowColor) {}
    public void clearShadowLayer() {}

    public Typeface getTypeface() { return typeface; }
    public Typeface setTypeface(Typeface tf) { this.typeface = tf != null ? tf : Typeface.DEFAULT; return this.typeface; }
    public Align getTextAlign() { return textAlign; }
    public void setTextAlign(Align align) { this.textAlign = align != null ? align : Align.LEFT; }
    public float getTextSize() { return textSize; }
    public void setTextSize(float textSize) { this.textSize = Math.max(1f, textSize); }
    public float getTextScaleX() { return textScaleX; }
    public void setTextScaleX(float scaleX) { this.textScaleX = scaleX; }
    public float getTextSkewX() { return textSkewX; }
    public void setTextSkewX(float skewX) { this.textSkewX = skewX; }
    public float getLetterSpacing() { return letterSpacing; }
    public void setLetterSpacing(float letterSpacing) { this.letterSpacing = letterSpacing; }
    private java.util.Locale textLocale = java.util.Locale.getDefault();
    private android.os.LocaleList textLocales;
    private String fontFeatureSettings;
    private String fontVariationSettings;

    public java.util.Locale getTextLocale() { return textLocale != null ? textLocale : java.util.Locale.getDefault(); }
    public void setTextLocale(java.util.Locale locale) { this.textLocale = locale != null ? locale : java.util.Locale.getDefault(); }
    public android.os.LocaleList getTextLocales() {
        return textLocales != null ? textLocales : new android.os.LocaleList(getTextLocale());
    }
    public void setTextLocales(android.os.LocaleList locales) {
        this.textLocales = locales;
        if (locales != null && !locales.isEmpty()) this.textLocale = locales.get(0);
    }
    public String getFontFeatureSettings() { return fontFeatureSettings; }
    public void setFontFeatureSettings(String settings) { this.fontFeatureSettings = settings; }
    public String getFontVariationSettings() { return fontVariationSettings; }
    public boolean setFontVariationSettings(String settings) { this.fontVariationSettings = settings; return true; }
    public float getWordSpacing() { return 0f; }
    public void setWordSpacing(float wordSpacing) {}

    public Font toAwtFont() {
        Font f = (typeface != null ? typeface : Typeface.DEFAULT).toAwtFont(textSize);
        if (isFakeBoldText() && !f.isBold()) {
            f = f.deriveFont(f.getStyle() | Font.BOLD);
        }
        return f;
    }

    public BasicStroke toAwtStroke() {
        int cap = switch (strokeCap) {
            case ROUND -> BasicStroke.CAP_ROUND;
            case SQUARE -> BasicStroke.CAP_SQUARE;
            default -> BasicStroke.CAP_BUTT;
        };
        int join = switch (strokeJoin) {
            case ROUND -> BasicStroke.JOIN_ROUND;
            case BEVEL -> BasicStroke.JOIN_BEVEL;
            default -> BasicStroke.JOIN_MITER;
        };
        float w = strokeWidth <= 0f ? 1f : strokeWidth;
        if (pathEffect instanceof DashPathEffect d && d.intervals != null && d.intervals.length >= 2) {
            return new BasicStroke(w, cap, join, Math.max(1f, strokeMiter), d.intervals, d.phase);
        }
        return new BasicStroke(w, cap, join, Math.max(1f, strokeMiter));
    }

    private java.awt.FontMetrics awtMetrics() {
        synchronized (METRICS_G2D) {
            return METRICS_G2D.getFontMetrics(toAwtFont());
        }
    }

    public float ascent() { return -awtMetrics().getAscent(); }
    public float descent() { return awtMetrics().getDescent(); }

    public float getFontMetrics(FontMetrics metrics) {
        java.awt.FontMetrics fm = awtMetrics();
        if (metrics != null) {
            metrics.ascent = -fm.getAscent();
            metrics.top = -fm.getMaxAscent();
            metrics.descent = fm.getDescent();
            metrics.bottom = fm.getMaxDescent();
            metrics.leading = fm.getLeading();
        }
        return fm.getHeight();
    }

    public FontMetrics getFontMetrics() {
        FontMetrics fm = new FontMetrics();
        getFontMetrics(fm);
        return fm;
    }

    public int getFontMetricsInt(FontMetricsInt fmi) {
        java.awt.FontMetrics fm = awtMetrics();
        if (fmi != null) {
            fmi.ascent = -fm.getAscent();
            fmi.top = -fm.getMaxAscent();
            fmi.descent = fm.getDescent();
            fmi.bottom = fm.getMaxDescent();
            fmi.leading = fm.getLeading();
        }
        return fm.getHeight();
    }

    public FontMetricsInt getFontMetricsInt() {
        FontMetricsInt fmi = new FontMetricsInt();
        getFontMetricsInt(fmi);
        return fmi;
    }

    public float measureText(String text) {
        if (text == null || text.isEmpty()) return 0f;
        return awtMetrics().stringWidth(text);
    }

    public float measureText(String text, int start, int end) {
        if (text == null || start >= end) return 0f;
        return measureText(text.substring(Math.max(0, start), Math.min(text.length(), end)));
    }

    public float measureText(CharSequence text, int start, int end) {
        if (text == null || start >= end) return 0f;
        return measureText(text.subSequence(Math.max(0, start), Math.min(text.length(), end)).toString());
    }

    public float measureText(char[] text, int index, int count) {
        if (text == null || count <= 0) return 0f;
        return measureText(new String(text, index, count));
    }

    public int getTextWidths(String text, float[] widths) {
        if (text == null || widths == null) return 0;
        java.awt.FontMetrics fm = awtMetrics();
        int n = Math.min(text.length(), widths.length);
        for (int i = 0; i < n; i++) widths[i] = fm.charWidth(text.charAt(i));
        return n;
    }

    public int getTextWidths(CharSequence text, int start, int end, float[] widths) {
        if (text == null || widths == null || start >= end) return 0;
        return getTextWidths(text.subSequence(start, end).toString(), widths);
    }

    public int getTextWidths(char[] text, int index, int count, float[] widths) {
        if (text == null || widths == null || count <= 0) return 0;
        return getTextWidths(new String(text, index, count), widths);
    }

    public int breakText(CharSequence text, int start, int end, boolean measureForwards, float maxWidth, float[] measuredWidth) {
        if (text == null || start >= end) return 0;
        String sub = text.subSequence(start, end).toString();
        return breakText(sub, measureForwards, maxWidth, measuredWidth);
    }

    public int breakText(String text, boolean measureForwards, float maxWidth, float[] measuredWidth) {
        if (text == null || text.isEmpty()) return 0;
        java.awt.FontMetrics fm = awtMetrics();
        float acc = 0f;
        int count = 0;
        for (int i = 0; i < text.length(); i++) {
            float cw = fm.charWidth(text.charAt(i));
            if (acc + cw > maxWidth && count > 0) break;
            acc += cw;
            count++;
        }
        if (measuredWidth != null && measuredWidth.length > 0) measuredWidth[0] = acc;
        return count;
    }

    public void getTextBounds(String text, int start, int end, Rect bounds) {
        if (bounds == null) return;
        java.awt.FontMetrics fm = awtMetrics();
        int w = (text != null && end > start) ? fm.stringWidth(text.substring(start, end)) : 0;
        bounds.set(0, -fm.getAscent(), w, fm.getDescent());
    }

    public void getTextBounds(CharSequence text, int start, int end, Rect bounds) {
        getTextBounds(text != null ? text.toString() : "", start, end, bounds);
    }

    public void getTextBounds(char[] text, int index, int count, Rect bounds) {
        getTextBounds(text != null ? new String(text, index, count) : "", 0, count, bounds);
    }

    public float getTextRunAdvances(char[] chars, int index, int count, int contextIndex, int contextCount,
                                    boolean isRtl, float[] advances, int advancesIndex) {
        java.awt.FontMetrics fm = awtMetrics();
        float total = 0f;
        for (int i = 0; i < count; i++) {
            float w = fm.charWidth(chars[index + i]);
            if (advances != null && advancesIndex + i < advances.length) advances[advancesIndex + i] = w;
            total += w;
        }
        return total;
    }
}

// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics;

import java.awt.Graphics2D;
import java.awt.image.BufferedImage;
import java.io.OutputStream;
import javax.imageio.ImageIO;

public final class Bitmap {
    public enum Config { ALPHA_8, RGB_565, ARGB_4444, ARGB_8888, RGBA_F16, HARDWARE }
    public enum CompressFormat { JPEG, PNG, WEBP, WEBP_LOSSY, WEBP_LOSSLESS }

    final BufferedImage image;
    private final Config config;
    private int density = 420;
    private boolean recycled = false;

    public Bitmap(BufferedImage img, Config config) {
        this.image = img;
        this.config = config != null ? config : Config.ARGB_8888;
    }

    public BufferedImage toAwtImage() { return image; }

    public static Bitmap createBitmap(int width, int height, Config config) {
        int w = Math.max(1, width);
        int h = Math.max(1, height);
        return new Bitmap(new BufferedImage(w, h, BufferedImage.TYPE_INT_ARGB), config);
    }

    public static Bitmap createBitmap(int width, int height, Config config, boolean hasAlpha) {
        return createBitmap(width, height, config);
    }

    public static Bitmap createBitmap(int width, int height, Config config, boolean hasAlpha, ColorSpace colorSpace) {
        return createBitmap(width, height, config);
    }

    public static Bitmap createBitmap(android.util.DisplayMetrics display, int width, int height, Config config, boolean hasAlpha, ColorSpace colorSpace) {
        Bitmap b = createBitmap(width, height, config);
        if (display != null && display.densityDpi > 0) b.setDensity(display.densityDpi);
        return b;
    }

    public ColorSpace getColorSpace() {
        return ColorSpace.get(ColorSpace.Named.SRGB);
    }

    public static Bitmap createBitmap(int[] colors, int width, int height, Config config) {
        Bitmap bmp = createBitmap(width, height, config);
        if (colors != null) bmp.setPixels(colors, 0, width, 0, 0, width, height);
        return bmp;
    }

    public static Bitmap createBitmap(Bitmap src) {
        if (src == null) return createBitmap(1, 1, Config.ARGB_8888);
        return createBitmap(src, 0, 0, src.getWidth(), src.getHeight(), null, true);
    }

    public static Bitmap createBitmap(Bitmap src, int x, int y, int width, int height) {
        return createBitmap(src, x, y, width, height, null, true);
    }

    public static Bitmap createBitmap(Bitmap src, int x, int y, int width, int height, Matrix m, boolean filter) {
        Bitmap dst = createBitmap(Math.max(1, width), Math.max(1, height), src.config);
        Graphics2D g = dst.image.createGraphics();
        if (m != null) g.setTransform(m.toAffineTransform());
        g.drawImage(src.image, 0, 0, width, height, x, y, x + width, y + height, null);
        g.dispose();
        return dst;
    }

    public static Bitmap createScaledBitmap(Bitmap src, int dstWidth, int dstHeight, boolean filter) {
        Bitmap dst = createBitmap(Math.max(1, dstWidth), Math.max(1, dstHeight), src.config);
        Graphics2D g = dst.image.createGraphics();
        g.drawImage(src.image, 0, 0, dstWidth, dstHeight, null);
        g.dispose();
        return dst;
    }

    public int getWidth() { return image.getWidth(); }
    public int getHeight() { return image.getHeight(); }
    public Config getConfig() { return config; }
    public int getDensity() { return density; }
    public void setDensity(int density) { this.density = density; }
    public boolean isMutable() { return true; }
    public boolean isRecycled() { return recycled; }
    public void recycle() { recycled = true; }
    public int getByteCount() { return getWidth() * getHeight() * 4; }
    public int getAllocationByteCount() { return getByteCount(); }
    public boolean hasAlpha() { return true; }
    public void setHasAlpha(boolean hasAlpha) {}
    public void prepareToDraw() {}

    public int getPixel(int x, int y) { return image.getRGB(x, y); }
    public void setPixel(int x, int y, int color) { image.setRGB(x, y, color); }

    public void getPixels(int[] pixels, int offset, int stride, int x, int y, int width, int height) {
        image.getRGB(x, y, width, height, pixels, offset, stride);
    }

    public void setPixels(int[] pixels, int offset, int stride, int x, int y, int width, int height) {
        image.setRGB(x, y, width, height, pixels, offset, stride);
    }

    public void eraseColor(int c) {
        Graphics2D g = image.createGraphics();
        g.setComposite(java.awt.AlphaComposite.Src);
        g.setColor(Color.toAwt(c));
        g.fillRect(0, 0, getWidth(), getHeight());
        g.dispose();
    }

    public Bitmap copy(Config config, boolean isMutable) {
        return createBitmap(this);
    }

    public boolean compress(CompressFormat format, int quality, OutputStream stream) {
        try {
            String fmt = (format == CompressFormat.JPEG) ? "jpg" : "png";
            return ImageIO.write(image, fmt, stream);
        } catch (Exception e) {
            return false;
        }
    }
}

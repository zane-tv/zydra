// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics;

import java.awt.AlphaComposite;
import java.awt.Composite;
import java.awt.Graphics2D;
import java.awt.RenderingHints;
import java.awt.Shape;
import java.awt.geom.*;
import java.awt.image.BufferedImage;
import java.util.*;

/**
 * Clean-room {@code android.graphics.Canvas} backed by headless Java2D ({@link BufferedImage}
 * and {@link Graphics2D}) with full transform/clip save-restore stacks, offscreen layers,
 * anti-aliased paths, gradients, bitmaps, and full Unicode text rendering.
 */
public class Canvas {
    public static final int ALL_SAVE_FLAG = 0x1F;

    private static final class SavedState {
        final AffineTransform transform;
        final Shape clip;
        final BufferedImage layerImage;
        final Graphics2D prevG2d;
        final RectF layerBounds;
        final float layerAlpha;

        SavedState(AffineTransform t, Shape c, BufferedImage layer, Graphics2D prev, RectF bounds, float alpha) {
            this.transform = t;
            this.clip = c;
            this.layerImage = layer;
            this.prevG2d = prev;
            this.layerBounds = bounds;
            this.layerAlpha = alpha;
        }
    }

    protected Bitmap bitmap;
    protected Graphics2D g;
    private final Deque<SavedState> stack = new ArrayDeque<>();
    private int width;
    private int height;

    public Canvas() {
        initBitmap(Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888));
    }

    public Canvas(Bitmap bitmap) {
        initBitmap(bitmap != null ? bitmap : Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888));
    }

    private void initBitmap(Bitmap bitmap) {
        if (this.g != null) this.g.dispose();
        this.bitmap = bitmap != null ? bitmap : Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888);
        this.width = this.bitmap.getWidth();
        this.height = this.bitmap.getHeight();
        this.g = createConfiguredGraphics(this.bitmap.toAwtImage());
        this.stack.clear();
    }

    public void setBitmap(Bitmap bitmap) {
        initBitmap(bitmap);
    }

    static Graphics2D createConfiguredGraphics(BufferedImage img) {
        Graphics2D g2 = img.createGraphics();
        g2.setRenderingHint(RenderingHints.KEY_ANTIALIASING, RenderingHints.VALUE_ANTIALIAS_ON);
        g2.setRenderingHint(RenderingHints.KEY_TEXT_ANTIALIASING, RenderingHints.VALUE_TEXT_ANTIALIAS_ON);
        g2.setRenderingHint(RenderingHints.KEY_RENDERING, RenderingHints.VALUE_RENDER_QUALITY);
        g2.setRenderingHint(RenderingHints.KEY_INTERPOLATION, RenderingHints.VALUE_INTERPOLATION_BILINEAR);
        g2.setRenderingHint(RenderingHints.KEY_FRACTIONALMETRICS, RenderingHints.VALUE_FRACTIONALMETRICS_ON);
        return g2;
    }

    public Bitmap getBitmap() { return bitmap; }
    public boolean isHardwareAccelerated() { return false; }
    public int getWidth() { return width; }
    public int getHeight() { return height; }
    public int getDensity() { return bitmap != null ? bitmap.getDensity() : 420; }
    public void setDensity(int density) { if (bitmap != null) bitmap.setDensity(density); }
    public int getMaximumBitmapWidth() { return 4096; }
    public int getMaximumBitmapHeight() { return 4096; }

    public int save() {
        int count = stack.size() + 1;
        stack.push(new SavedState(g.getTransform(), g.getClip(), null, null, null, 1f));
        return count;
    }

    public int saveLayer(RectF bounds, Paint paint) {
        return saveLayer(bounds, paint, ALL_SAVE_FLAG);
    }

    public int saveLayer(RectF bounds, Paint paint, int saveFlags) {
        float l = bounds != null ? bounds.left : 0f;
        float t = bounds != null ? bounds.top : 0f;
        float r = bounds != null ? bounds.right : width;
        float b = bounds != null ? bounds.bottom : height;
        return saveLayer(l, t, r, b, paint);
    }

    public int saveLayer(float left, float top, float right, float bottom, Paint paint) {
        int alpha = paint != null ? paint.getAlpha() : 255;
        return saveLayerAlpha(left, top, right, bottom, alpha);
    }

    public int saveLayerAlpha(RectF bounds, int alpha) {
        float l = bounds != null ? bounds.left : 0f;
        float t = bounds != null ? bounds.top : 0f;
        float r = bounds != null ? bounds.right : width;
        float b = bounds != null ? bounds.bottom : height;
        return saveLayerAlpha(l, t, r, b, alpha);
    }

    public int saveLayerAlpha(float left, float top, float right, float bottom, int alpha) {
        int count = stack.size() + 1;
        int w = Math.max(1, Math.min(width, (int) Math.ceil(right - left)));
        int h = Math.max(1, Math.min(height, (int) Math.ceil(bottom - top)));
        BufferedImage layer = new BufferedImage(w, h, BufferedImage.TYPE_INT_ARGB);
        Graphics2D layerG = createConfiguredGraphics(layer);
        AffineTransform oldTx = g.getTransform();
        Shape oldClip = g.getClip();
        layerG.translate(-left, -top);
        stack.push(new SavedState(oldTx, oldClip, layer, g, new RectF(left, top, left + w, top + h),
                Math.max(0f, Math.min(1f, alpha / 255f))));
        this.g = layerG;
        return count;
    }

    public void restore() {
        if (stack.isEmpty()) return;
        SavedState st = stack.pop();
        if (st.layerImage != null && st.prevG2d != null) {
            g.dispose();
            this.g = st.prevG2d;
            Composite prevComp = g.getComposite();
            g.setComposite(AlphaComposite.getInstance(AlphaComposite.SRC_OVER, st.layerAlpha));
            g.drawImage(st.layerImage, Math.round(st.layerBounds.left), Math.round(st.layerBounds.top), null);
            g.setComposite(prevComp);
        }
        g.setTransform(st.transform);
        g.setClip(st.clip);
    }

    public int getSaveCount() { return stack.size() + 1; }

    public void restoreToCount(int saveCount) {
        int target = Math.max(1, saveCount);
        while (getSaveCount() > target && !stack.isEmpty()) {
            restore();
        }
    }

    public void translate(float dx, float dy) { g.translate(dx, dy); }
    public void scale(float sx, float sy) { g.scale(sx, sy); }
    public void scale(float sx, float sy, float px, float py) { g.translate(px, py); g.scale(sx, sy); g.translate(-px, -py); }
    public void rotate(float degrees) { g.rotate(Math.toRadians(degrees)); }
    public void rotate(float degrees, float px, float py) { g.rotate(Math.toRadians(degrees), px, py); }
    public void skew(float sx, float sy) { g.shear(sx, sy); }
    public void concat(Matrix matrix) { if (matrix != null) g.transform(matrix.toAffineTransform()); }
    public void setMatrix(Matrix matrix) {
        if (matrix == null) g.setTransform(new AffineTransform());
        else g.setTransform(matrix.toAffineTransform());
    }
    public void getMatrix(Matrix ctm) { if (ctm != null) ctm.setFromAffine(g.getTransform()); }
    public Matrix getMatrix() { Matrix m = new Matrix(); getMatrix(m); return m; }

    public boolean clipRect(RectF rect) { return rect != null && clipRect(rect.left, rect.top, rect.right, rect.bottom); }
    public boolean clipRect(Rect rect) { return rect != null && clipRect(rect.left, rect.top, rect.right, rect.bottom); }
    public boolean clipRect(float left, float top, float right, float bottom) {
        g.clip(new Rectangle2D.Float(left, top, Math.max(0f, right - left), Math.max(0f, bottom - top)));
        return g.getClipBounds() == null || !g.getClipBounds().isEmpty();
    }
    public boolean clipRect(int left, int top, int right, int bottom) {
        return clipRect((float) left, (float) top, (float) right, (float) bottom);
    }
    public boolean clipRect(float left, float top, float right, float bottom, Region.Op op) {
        if (op == Region.Op.DIFFERENCE) return clipOutRect(left, top, right, bottom);
        return clipRect(left, top, right, bottom);
    }
    public boolean clipRect(RectF rect, Region.Op op) {
        return rect != null && clipRect(rect.left, rect.top, rect.right, rect.bottom, op);
    }
    public boolean clipRect(Rect rect, Region.Op op) {
        return rect != null && clipRect(rect.left, rect.top, rect.right, rect.bottom, op);
    }
    public boolean clipPath(Path path, Region.Op op) {
        if (op == Region.Op.DIFFERENCE) return clipOutPath(path);
        return clipPath(path);
    }
    public boolean clipOutRect(float left, float top, float right, float bottom) {
        Area current = g.getClip() != null ? new Area(g.getClip()) : new Area(new Rectangle2D.Float(0, 0, width, height));
        current.subtract(new Area(new Rectangle2D.Float(left, top, Math.max(0f, right - left), Math.max(0f, bottom - top))));
        g.setClip(current);
        return !current.isEmpty();
    }
    public boolean clipOutRect(RectF rect) { return rect != null && clipOutRect(rect.left, rect.top, rect.right, rect.bottom); }
    public boolean clipOutRect(Rect rect) { return rect != null && clipOutRect(rect.left, rect.top, rect.right, rect.bottom); }
    public boolean clipPath(Path path) {
        if (path == null || path.isEmpty()) return false;
        g.clip(path.toAwtPath());
        return true;
    }
    public boolean clipOutPath(Path path) {
        if (path == null || path.isEmpty()) return true;
        Area current = g.getClip() != null ? new Area(g.getClip()) : new Area(new Rectangle2D.Float(0, 0, width, height));
        current.subtract(new Area(path.toAwtPath()));
        g.setClip(current);
        return !current.isEmpty();
    }

    public boolean getClipBounds(Rect bounds) {
        if (bounds == null) return true;
        java.awt.Rectangle r = g.getClipBounds();
        if (r == null) { bounds.set(0, 0, width, height); return true; }
        bounds.set(r.x, r.y, r.x + r.width, r.y + r.height);
        return !bounds.isEmpty();
    }
    public Rect getClipBounds() { Rect r = new Rect(); getClipBounds(r); return r; }

    public boolean quickReject(RectF rect) { return false; }
    public boolean quickReject(float left, float top, float right, float bottom) { return false; }
    public boolean quickReject(Path path) { return false; }

    private void applyPaint(Paint paint) {
        if (paint == null) {
            g.setComposite(AlphaComposite.SrcOver);
            g.setColor(java.awt.Color.BLACK);
            return;
        }
        Composite comp = resolveComposite(paint);
        g.setComposite(comp);
        Shader shader = paint.getShader();
        java.awt.Paint awtPaint = shader != null ? shader.toAwtPaint() : null;
        if (awtPaint != null) {
            g.setPaint(awtPaint);
        } else {
            int argb = paint.getColor();
            if (paint.getColorFilter() instanceof PorterDuffColorFilter cf) {
                argb = cf.color;
            } else if (paint.getColorFilter() instanceof BlendModeColorFilter bcf) {
                argb = bcf.color;
            }
            g.setColor(Color.toAwt(argb));
        }
        g.setStroke(paint.toAwtStroke());
    }

    private static Composite resolveComposite(Paint paint) {
        int rule = AlphaComposite.SRC_OVER;
        if (paint.getXfermode() instanceof PorterDuffXfermode pd) {
            rule = mapPorterDuff(pd.mode);
        } else if (paint.getBlendMode() != null) {
            rule = mapBlendMode(paint.getBlendMode());
        }
        return AlphaComposite.getInstance(rule, 1.0f);
    }

    private static int mapPorterDuff(PorterDuff.Mode mode) {
        if (mode == null) return AlphaComposite.SRC_OVER;
        return switch (mode) {
            case CLEAR -> AlphaComposite.CLEAR;
            case SRC -> AlphaComposite.SRC;
            case DST -> AlphaComposite.DST;
            case DST_OVER -> AlphaComposite.DST_OVER;
            case SRC_IN -> AlphaComposite.SRC_IN;
            case DST_IN -> AlphaComposite.DST_IN;
            case SRC_OUT -> AlphaComposite.SRC_OUT;
            case DST_OUT -> AlphaComposite.DST_OUT;
            case SRC_ATOP -> AlphaComposite.SRC_ATOP;
            case DST_ATOP -> AlphaComposite.DST_ATOP;
            case XOR -> AlphaComposite.XOR;
            default -> AlphaComposite.SRC_OVER;
        };
    }

    private static int mapBlendMode(BlendMode mode) {
        return switch (mode) {
            case CLEAR -> AlphaComposite.CLEAR;
            case SRC -> AlphaComposite.SRC;
            case DST -> AlphaComposite.DST;
            case DST_OVER -> AlphaComposite.DST_OVER;
            case SRC_IN -> AlphaComposite.SRC_IN;
            case DST_IN -> AlphaComposite.DST_IN;
            case SRC_OUT -> AlphaComposite.SRC_OUT;
            case DST_OUT -> AlphaComposite.DST_OUT;
            case SRC_ATOP -> AlphaComposite.SRC_ATOP;
            case DST_ATOP -> AlphaComposite.DST_ATOP;
            case XOR -> AlphaComposite.XOR;
            default -> AlphaComposite.SRC_OVER;
        };
    }

    private void drawShape(Shape shape, Paint paint) {
        if (shape == null || paint == null) return;
        applyPaint(paint);
        Paint.Style st = paint.getStyle();
        if (st == Paint.Style.FILL || st == Paint.Style.FILL_AND_STROKE) {
            g.fill(shape);
        }
        if (st == Paint.Style.STROKE || st == Paint.Style.FILL_AND_STROKE) {
            g.draw(shape);
        }
    }

    public void drawColor(int color) { drawColor(color, PorterDuff.Mode.SRC_OVER); }
    public void drawColor(int color, PorterDuff.Mode mode) {
        Composite prev = g.getComposite();
        g.setComposite(AlphaComposite.getInstance(mapPorterDuff(mode), 1f));
        g.setColor(Color.toAwt(color));
        g.fillRect(-10000, -10000, width + 20000, height + 20000);
        g.setComposite(prev);
    }
    public void drawColor(int color, BlendMode mode) {
        Composite prev = g.getComposite();
        g.setComposite(AlphaComposite.getInstance(mapBlendMode(mode), 1f));
        g.setColor(Color.toAwt(color));
        g.fillRect(-10000, -10000, width + 20000, height + 20000);
        g.setComposite(prev);
    }
    public void drawARGB(int a, int r, int gC, int b) { drawColor(Color.argb(a, r, gC, b)); }
    public void drawRGB(int r, int gC, int b) { drawColor(Color.rgb(r, gC, b)); }
    public void drawPaint(Paint paint) { drawRect(-10000, -10000, width + 10000, height + 10000, paint); }

    public void drawRect(RectF rect, Paint paint) { if (rect != null) drawRect(rect.left, rect.top, rect.right, rect.bottom, paint); }
    public void drawRect(Rect r, Paint paint) { if (r != null) drawRect(r.left, r.top, r.right, r.bottom, paint); }
    public void drawRect(float left, float top, float right, float bottom, Paint paint) {
        drawShape(new Rectangle2D.Float(left, top, Math.max(0f, right - left), Math.max(0f, bottom - top)), paint);
    }

    public void drawRoundRect(RectF rect, float rx, float ry, Paint paint) {
        if (rect != null) drawRoundRect(rect.left, rect.top, rect.right, rect.bottom, rx, ry, paint);
    }
    public void drawRoundRect(float left, float top, float right, float bottom, float rx, float ry, Paint paint) {
        drawShape(new RoundRectangle2D.Float(left, top, Math.max(0f, right - left), Math.max(0f, bottom - top), rx * 2f, ry * 2f), paint);
    }

    public void drawOval(RectF oval, Paint paint) { if (oval != null) drawOval(oval.left, oval.top, oval.right, oval.bottom, paint); }
    public void drawOval(float left, float top, float right, float bottom, Paint paint) {
        drawShape(new Ellipse2D.Float(left, top, Math.max(0f, right - left), Math.max(0f, bottom - top)), paint);
    }

    public void drawCircle(float cx, float cy, float radius, Paint paint) {
        if (radius <= 0f) return;
        drawOval(cx - radius, cy - radius, cx + radius, cy + radius, paint);
    }

    public void drawArc(RectF oval, float startAngle, float sweepAngle, boolean useCenter, Paint paint) {
        if (oval != null) drawArc(oval.left, oval.top, oval.right, oval.bottom, startAngle, sweepAngle, useCenter, paint);
    }
    public void drawArc(float left, float top, float right, float bottom, float startAngle, float sweepAngle, boolean useCenter, Paint paint) {
        int type = useCenter ? Arc2D.PIE : Arc2D.OPEN;
        drawShape(new Arc2D.Float(left, top, Math.max(0f, right - left), Math.max(0f, bottom - top), -startAngle, -sweepAngle, type), paint);
    }

    public void drawLine(float startX, float startY, float stopX, float stopY, Paint paint) {
        if (paint == null) return;
        applyPaint(paint);
        g.draw(new Line2D.Float(startX, startY, stopX, stopY));
    }

    public void drawLines(float[] pts, int offset, int count, Paint paint) {
        if (pts == null || paint == null) return;
        for (int i = offset; i + 3 < Math.min(pts.length, offset + count); i += 4) {
            drawLine(pts[i], pts[i + 1], pts[i + 2], pts[i + 3], paint);
        }
    }
    public void drawLines(float[] pts, Paint paint) { if (pts != null) drawLines(pts, 0, pts.length, paint); }

    public void drawPoint(float x, float y, Paint paint) {
        if (paint == null) return;
        float r = Math.max(1f, paint.getStrokeWidth() * 0.5f);
        drawCircle(x, y, r, paint);
    }
    public void drawPoints(float[] pts, int offset, int count, Paint paint) {
        if (pts == null || paint == null) return;
        for (int i = offset; i + 1 < Math.min(pts.length, offset + count); i += 2) {
            drawPoint(pts[i], pts[i + 1], paint);
        }
    }
    public void drawPoints(float[] pts, Paint paint) { if (pts != null) drawPoints(pts, 0, pts.length, paint); }

    public void drawPath(Path path, Paint paint) {
        if (path == null || path.isEmpty() || paint == null) return;
        drawShape(path.toAwtPath(), paint);
    }

    public void drawText(String text, float x, float y, Paint paint) {
        if (text == null || text.isEmpty() || paint == null) return;
        applyPaint(paint);
        g.setFont(paint.toAwtFont());
        float drawX = x;
        if (paint.getTextAlign() == Paint.Align.CENTER) {
            drawX -= paint.measureText(text) * 0.5f;
        } else if (paint.getTextAlign() == Paint.Align.RIGHT) {
            drawX -= paint.measureText(text);
        }
        g.drawString(text, drawX, y);
    }
    public void drawText(String text, int start, int end, float x, float y, Paint paint) {
        if (text != null && end > start) drawText(text.substring(Math.max(0, start), Math.min(text.length(), end)), x, y, paint);
    }
    public void drawText(CharSequence text, int start, int end, float x, float y, Paint paint) {
        if (text != null && end > start) drawText(text.subSequence(Math.max(0, start), Math.min(text.length(), end)).toString(), x, y, paint);
    }
    public void drawText(char[] text, int index, int count, float x, float y, Paint paint) {
        if (text != null && count > 0) drawText(new String(text, index, count), x, y, paint);
    }
    public void drawTextRun(CharSequence text, int start, int end, int contextStart, int contextEnd, float x, float y, boolean isRtl, Paint paint) {
        drawText(text, start, end, x, y, paint);
    }
    public void drawTextRun(char[] text, int index, int count, int contextIndex, int contextCount, float x, float y, boolean isRtl, Paint paint) {
        drawText(text, index, count, x, y, paint);
    }

    public void drawBitmap(Bitmap bitmap, float left, float top, Paint paint) {
        if (bitmap == null || bitmap.isRecycled()) return;
        Composite prev = g.getComposite();
        if (paint != null) {
            float alpha = paint.getAlpha() / 255f;
            g.setComposite(AlphaComposite.getInstance(AlphaComposite.SRC_OVER, Math.max(0f, Math.min(1f, alpha))));
        }
        g.drawImage(bitmap.toAwtImage(), Math.round(left), Math.round(top), null);
        g.setComposite(prev);
    }

    public void drawBitmap(Bitmap bitmap, Rect src, Rect dst, Paint paint) {
        if (bitmap == null || dst == null) return;
        drawBitmap(bitmap, src, new RectF(dst), paint);
    }

    public void drawBitmap(Bitmap bitmap, Rect src, RectF dst, Paint paint) {
        if (bitmap == null || dst == null) return;
        int sx1 = src != null ? src.left : 0;
        int sy1 = src != null ? src.top : 0;
        int sx2 = src != null ? src.right : bitmap.getWidth();
        int sy2 = src != null ? src.bottom : bitmap.getHeight();
        Composite prev = g.getComposite();
        if (paint != null) {
            float alpha = paint.getAlpha() / 255f;
            g.setComposite(AlphaComposite.getInstance(AlphaComposite.SRC_OVER, Math.max(0f, Math.min(1f, alpha))));
        }
        g.drawImage(bitmap.toAwtImage(),
                Math.round(dst.left), Math.round(dst.top), Math.round(dst.right), Math.round(dst.bottom),
                sx1, sy1, sx2, sy2, null);
        g.setComposite(prev);
    }

    public void drawBitmap(Bitmap bitmap, Matrix matrix, Paint paint) {
        if (bitmap == null) return;
        save();
        if (matrix != null) concat(matrix);
        drawBitmap(bitmap, 0, 0, paint);
        restore();
    }

    public void drawRenderNode(RenderNode renderNode) {
        if (renderNode == null || !renderNode.hasDisplayList()) return;
        renderNode.drawOnto(this);
    }

    public void enableZ() {}
    public void disableZ() {}
}

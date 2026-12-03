// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics;

import java.awt.geom.*;

public class Path {
    public enum FillType { WINDING, EVEN_ODD, INVERSE_WINDING, INVERSE_EVEN_ODD }
    public enum Direction { CW, CCW }
    public enum Op { DIFFERENCE, INTERSECT, UNION, XOR, REVERSE_DIFFERENCE }

    private Path2D.Float path = new Path2D.Float(Path2D.WIND_NON_ZERO);
    private FillType fillType = FillType.WINDING;
    private float lastX = 0f;
    private float lastY = 0f;
    private boolean empty = true;

    public Path() {}
    public Path(Path src) {
        if (src != null) set(src);
    }

    public Path2D.Float toAwtPath() { return path; }

    public void reset() {
        path = new Path2D.Float(fillType == FillType.EVEN_ODD || fillType == FillType.INVERSE_EVEN_ODD
                ? Path2D.WIND_EVEN_ODD : Path2D.WIND_NON_ZERO);
        lastX = 0f; lastY = 0f; empty = true;
    }

    public void rewind() { reset(); }

    public void set(Path src) {
        if (src == null) { reset(); return; }
        this.fillType = src.fillType;
        this.path = (Path2D.Float) src.path.clone();
        this.lastX = src.lastX;
        this.lastY = src.lastY;
        this.empty = src.empty;
    }

    public FillType getFillType() { return fillType; }
    public void setFillType(FillType ft) {
        this.fillType = ft != null ? ft : FillType.WINDING;
        path.setWindingRule((this.fillType == FillType.EVEN_ODD || this.fillType == FillType.INVERSE_EVEN_ODD)
                ? Path2D.WIND_EVEN_ODD : Path2D.WIND_NON_ZERO);
    }

    public boolean isEmpty() { return empty; }
    public boolean isRect(RectF rect) { return false; }

    public void moveTo(float x, float y) { path.moveTo(x, y); lastX = x; lastY = y; empty = false; }
    public void rMoveTo(float dx, float dy) { moveTo(lastX + dx, lastY + dy); }
    public void lineTo(float x, float y) {
        if (empty) path.moveTo(0, 0);
        path.lineTo(x, y); lastX = x; lastY = y; empty = false;
    }
    public void rLineTo(float dx, float dy) { lineTo(lastX + dx, lastY + dy); }
    public void quadTo(float x1, float y1, float x2, float y2) {
        if (empty) path.moveTo(0, 0);
        path.quadTo(x1, y1, x2, y2); lastX = x2; lastY = y2; empty = false;
    }
    public void rQuadTo(float dx1, float dy1, float dx2, float dy2) {
        quadTo(lastX + dx1, lastY + dy1, lastX + dx2, lastY + dy2);
    }
    public void cubicTo(float x1, float y1, float x2, float y2, float x3, float y3) {
        if (empty) path.moveTo(0, 0);
        path.curveTo(x1, y1, x2, y2, x3, y3); lastX = x3; lastY = y3; empty = false;
    }
    public void rCubicTo(float dx1, float dy1, float dx2, float dy2, float dx3, float dy3) {
        cubicTo(lastX + dx1, lastY + dy1, lastX + dx2, lastY + dy2, lastX + dx3, lastY + dy3);
    }
    public void arcTo(RectF oval, float startAngle, float sweepAngle) {
        arcTo(oval.left, oval.top, oval.right, oval.bottom, startAngle, sweepAngle, false);
    }
    public void arcTo(RectF oval, float startAngle, float sweepAngle, boolean forceMoveTo) {
        arcTo(oval.left, oval.top, oval.right, oval.bottom, startAngle, sweepAngle, forceMoveTo);
    }
    public void arcTo(float left, float top, float right, float bottom, float startAngle, float sweepAngle, boolean forceMoveTo) {
        // Android angles increase clockwise in screen coords; Java2D Arc2D increases counter-clockwise
        Arc2D.Float arc = new Arc2D.Float(left, top, right - left, bottom - top, -startAngle, -sweepAngle, Arc2D.OPEN);
        path.append(arc, !forceMoveTo && !empty);
        Point2D end = arc.getEndPoint();
        if (end != null) { lastX = (float) end.getX(); lastY = (float) end.getY(); }
        empty = false;
    }
    public void close() { if (!empty) path.closePath(); }

    public void addRect(RectF rect, Direction dir) { addRect(rect.left, rect.top, rect.right, rect.bottom, dir); }
    public void addRect(float left, float top, float right, float bottom, Direction dir) {
        path.append(new Rectangle2D.Float(left, top, right - left, bottom - top), false);
        empty = false;
    }
    public void addOval(RectF oval, Direction dir) { addOval(oval.left, oval.top, oval.right, oval.bottom, dir); }
    public void addOval(float left, float top, float right, float bottom, Direction dir) {
        path.append(new Ellipse2D.Float(left, top, right - left, bottom - top), false);
        empty = false;
    }
    public void addCircle(float x, float y, float radius, Direction dir) {
        addOval(x - radius, y - radius, x + radius, y + radius, dir);
    }
    public void addArc(RectF oval, float startAngle, float sweepAngle) {
        arcTo(oval, startAngle, sweepAngle, true);
    }
    public void addArc(float left, float top, float right, float bottom, float startAngle, float sweepAngle) {
        arcTo(left, top, right, bottom, startAngle, sweepAngle, true);
    }
    public void addRoundRect(RectF rect, float rx, float ry, Direction dir) {
        addRoundRect(rect.left, rect.top, rect.right, rect.bottom, rx, ry, dir);
    }
    public void addRoundRect(float left, float top, float right, float bottom, float rx, float ry, Direction dir) {
        path.append(new RoundRectangle2D.Float(left, top, right - left, bottom - top, rx * 2f, ry * 2f), false);
        empty = false;
    }
    public void addRoundRect(RectF rect, float[] radii, Direction dir) {
        addRoundRect(rect.left, rect.top, rect.right, rect.bottom, radii, dir);
    }
    public void addRoundRect(float left, float top, float right, float bottom, float[] radii, Direction dir) {
        if (radii == null || radii.length < 8) {
            addRect(left, top, right, bottom, dir);
            return;
        }
        float w = Math.max(0f, right - left);
        float h = Math.max(0f, bottom - top);
        float tlX = Math.min(radii[0], w / 2f), tlY = Math.min(radii[1], h / 2f);
        float trX = Math.min(radii[2], w / 2f), trY = Math.min(radii[3], h / 2f);
        float brX = Math.min(radii[4], w / 2f), brY = Math.min(radii[5], h / 2f);
        float blX = Math.min(radii[6], w / 2f), blY = Math.min(radii[7], h / 2f);
        Path2D.Float p = new Path2D.Float();
        p.moveTo(left + tlX, top);
        p.lineTo(right - trX, top);
        if (trX > 0 || trY > 0) p.quadTo(right, top, right, top + trY);
        p.lineTo(right, bottom - brY);
        if (brX > 0 || brY > 0) p.quadTo(right, bottom, right - brX, bottom);
        p.lineTo(left + blX, bottom);
        if (blX > 0 || blY > 0) p.quadTo(left, bottom, left, bottom - blY);
        p.lineTo(left, top + tlY);
        if (tlX > 0 || tlY > 0) p.quadTo(left, top, left + tlX, top);
        p.closePath();
        path.append(p, false);
        empty = false;
    }

    public void addPath(Path src) {
        if (src != null && !src.empty) { path.append(src.path, false); empty = false; }
    }
    public void addPath(Path src, float dx, float dy) {
        if (src != null && !src.empty) {
            path.append(src.path.createTransformedShape(AffineTransform.getTranslateInstance(dx, dy)), false);
            empty = false;
        }
    }
    public void addPath(Path src, Matrix matrix) {
        if (src != null && !src.empty) {
            path.append(src.path.createTransformedShape(matrix.toAffineTransform()), false);
            empty = false;
        }
    }

    public void offset(float dx, float dy) {
        path.transform(AffineTransform.getTranslateInstance(dx, dy));
        lastX += dx; lastY += dy;
    }
    public void offset(float dx, float dy, Path dst) {
        if (dst != null) { dst.set(this); dst.offset(dx, dy); }
        else offset(dx, dy);
    }

    public void transform(Matrix matrix) {
        if (matrix != null) path.transform(matrix.toAffineTransform());
    }
    public void transform(Matrix matrix, Path dst) {
        if (dst != null) { dst.set(this); dst.transform(matrix); }
        else transform(matrix);
    }

    public void computeBounds(RectF bounds, boolean exact) {
        if (bounds == null) return;
        if (empty) { bounds.setEmpty(); return; }
        Rectangle2D r = path.getBounds2D();
        bounds.set((float) r.getMinX(), (float) r.getMinY(), (float) r.getMaxX(), (float) r.getMaxY());
    }

    public boolean op(Path other, Op op) {
        return op(this, other, op);
    }

    public boolean op(Path path1, Path path2, Op op) {
        if (path1 == null || path2 == null || op == null) return false;
        Area a1 = new Area(path1.path);
        Area a2 = new Area(path2.path);
        switch (op) {
            case DIFFERENCE -> a1.subtract(a2);
            case INTERSECT -> a1.intersect(a2);
            case UNION -> a1.add(a2);
            case XOR -> a1.exclusiveOr(a2);
            case REVERSE_DIFFERENCE -> { a2.subtract(a1); a1 = a2; }
        }
        reset();
        path.append(a1, false);
        empty = a1.isEmpty();
        return true;
    }
}

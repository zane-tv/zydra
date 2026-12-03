// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.graphics;

import java.awt.geom.AffineTransform;

public class Matrix {
    public static final int MSCALE_X = 0;
    public static final int MSKEW_X = 1;
    public static final int MTRANS_X = 2;
    public static final int MSKEW_Y = 3;
    public static final int MSCALE_Y = 4;
    public static final int MTRANS_Y = 5;
    public static final int MPERSP_0 = 6;
    public static final int MPERSP_1 = 7;
    public static final int MPERSP_2 = 8;

    public enum ScaleToFit { FILL, START, CENTER, END }

    private final float[] m = new float[9];

    public Matrix() { reset(); }
    public Matrix(Matrix src) {
        if (src != null) System.arraycopy(src.m, 0, this.m, 0, 9);
        else reset();
    }

    public void reset() {
        m[0] = 1; m[1] = 0; m[2] = 0;
        m[3] = 0; m[4] = 1; m[5] = 0;
        m[6] = 0; m[7] = 0; m[8] = 1;
    }

    public void set(Matrix src) {
        if (src == null) reset();
        else System.arraycopy(src.m, 0, this.m, 0, 9);
    }

    public boolean isIdentity() {
        return m[0] == 1 && m[1] == 0 && m[2] == 0
                && m[3] == 0 && m[4] == 1 && m[5] == 0
                && m[6] == 0 && m[7] == 0 && m[8] == 1;
    }

    public boolean isAffine() {
        return m[6] == 0 && m[7] == 0 && m[8] == 1;
    }

    public void getValues(float[] values) {
        if (values != null && values.length >= 9) System.arraycopy(m, 0, values, 0, 9);
    }

    public void setValues(float[] values) {
        if (values != null && values.length >= 9) System.arraycopy(values, 0, m, 0, 9);
    }

    public AffineTransform toAffineTransform() {
        return new AffineTransform(m[0], m[3], m[1], m[4], m[2], m[5]);
    }

    public void setFromAffine(AffineTransform at) {
        m[0] = (float) at.getScaleX();
        m[1] = (float) at.getShearX();
        m[2] = (float) at.getTranslateX();
        m[3] = (float) at.getShearY();
        m[4] = (float) at.getScaleY();
        m[5] = (float) at.getTranslateY();
        m[6] = 0f; m[7] = 0f; m[8] = 1f;
    }

    public void setTranslate(float dx, float dy) { reset(); m[2] = dx; m[5] = dy; }
    public void setScale(float sx, float sy) { reset(); m[0] = sx; m[4] = sy; }
    public void setScale(float sx, float sy, float px, float py) {
        setScale(sx, sy); m[2] = px - px * sx; m[5] = py - py * sy;
    }
    public void setRotate(float degrees) {
        AffineTransform at = AffineTransform.getRotateInstance(Math.toRadians(degrees));
        setFromAffine(at);
    }
    public void setRotate(float degrees, float px, float py) {
        AffineTransform at = AffineTransform.getRotateInstance(Math.toRadians(degrees), px, py);
        setFromAffine(at);
    }

    public boolean preTranslate(float dx, float dy) {
        AffineTransform at = toAffineTransform();
        at.translate(dx, dy);
        setFromAffine(at);
        return true;
    }
    public boolean postTranslate(float dx, float dy) {
        AffineTransform at = AffineTransform.getTranslateInstance(dx, dy);
        at.concatenate(toAffineTransform());
        setFromAffine(at);
        return true;
    }
    public boolean preScale(float sx, float sy) {
        AffineTransform at = toAffineTransform();
        at.scale(sx, sy);
        setFromAffine(at);
        return true;
    }
    public boolean preScale(float sx, float sy, float px, float py) {
        preTranslate(px, py); preScale(sx, sy); preTranslate(-px, -py); return true;
    }
    public boolean postScale(float sx, float sy) {
        AffineTransform at = AffineTransform.getScaleInstance(sx, sy);
        at.concatenate(toAffineTransform());
        setFromAffine(at);
        return true;
    }
    public boolean postScale(float sx, float sy, float px, float py) {
        postTranslate(-px, -py); postScale(sx, sy); postTranslate(px, py); return true;
    }
    public boolean preRotate(float degrees) {
        AffineTransform at = toAffineTransform();
        at.rotate(Math.toRadians(degrees));
        setFromAffine(at);
        return true;
    }
    public boolean preRotate(float degrees, float px, float py) {
        AffineTransform at = toAffineTransform();
        at.rotate(Math.toRadians(degrees), px, py);
        setFromAffine(at);
        return true;
    }
    public boolean postRotate(float degrees) {
        AffineTransform at = AffineTransform.getRotateInstance(Math.toRadians(degrees));
        at.concatenate(toAffineTransform());
        setFromAffine(at);
        return true;
    }
    public boolean postRotate(float degrees, float px, float py) {
        AffineTransform at = AffineTransform.getRotateInstance(Math.toRadians(degrees), px, py);
        at.concatenate(toAffineTransform());
        setFromAffine(at);
        return true;
    }
    public boolean preConcat(Matrix other) {
        if (other == null) return false;
        AffineTransform at = toAffineTransform();
        at.concatenate(other.toAffineTransform());
        setFromAffine(at);
        return true;
    }
    public boolean postConcat(Matrix other) {
        if (other == null) return false;
        AffineTransform at = other.toAffineTransform();
        at.concatenate(toAffineTransform());
        setFromAffine(at);
        return true;
    }
    public boolean invert(Matrix inverse) {
        try {
            AffineTransform inv = toAffineTransform().createInverse();
            if (inverse != null) inverse.setFromAffine(inv);
            return true;
        } catch (Exception e) {
            return false;
        }
    }
    public void mapPoints(float[] pts) {
        if (pts == null) return;
        toAffineTransform().transform(pts, 0, pts, 0, pts.length / 2);
    }
    public void mapPoints(float[] dst, float[] src) {
        if (dst == null || src == null) return;
        toAffineTransform().transform(src, 0, dst, 0, Math.min(dst.length, src.length) / 2);
    }
    public boolean mapRect(RectF dst, RectF src) {
        float[] pts = { src.left, src.top, src.right, src.top, src.right, src.bottom, src.left, src.bottom };
        mapPoints(pts);
        float minX = Math.min(Math.min(pts[0], pts[2]), Math.min(pts[4], pts[6]));
        float maxX = Math.max(Math.max(pts[0], pts[2]), Math.max(pts[4], pts[6]));
        float minY = Math.min(Math.min(pts[1], pts[3]), Math.min(pts[5], pts[7]));
        float maxY = Math.max(Math.max(pts[1], pts[3]), Math.max(pts[5], pts[7]));
        dst.set(minX, minY, maxX, maxY);
        return true;
    }
    public boolean mapRect(RectF rect) { return mapRect(rect, rect); }
}
